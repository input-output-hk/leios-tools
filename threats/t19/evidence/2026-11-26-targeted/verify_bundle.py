#!/usr/bin/env python3
"""Recheck the portable T19 block/EB evidence without a running devnet."""

import argparse
import hashlib
import importlib.util
import json
import subprocess
import sys
from pathlib import Path


def load_audit(repo: Path):
    script = repo / "proto-devnet/scripts/interop_audit.py"
    if not script.exists():
        raise SystemExit(f"interop_audit.py missing under {repo}")
    sys.path.insert(0, str(script.parent))
    spec = importlib.util.spec_from_file_location("interop_audit", script)
    audit = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(audit)
    return audit


def check_checksums(bundle: Path):
    for line in (bundle / "SHA256SUMS").read_text().splitlines():
        expected, relative = line.split("  ", 1)
        actual = hashlib.sha256((bundle / relative).read_bytes()).hexdigest()
        assert actual == expected, f"SHA256 mismatch: {relative}"


def ledger_id(audit, raw_tx: bytes):
    return audit.hash_bytes(audit.fields(raw_tx)[0]).hex()


def check_certificate_event(log: str, rb_slot: int, eb_slot: int, parent_hash: str):
    message = "net_node: T19 certificate assembled and verified before producing a certificate-suppressed RB "
    required = {
        "node_id=node-0",
        f"rb_slot={rb_slot}",
        f"eb_slot={eb_slot}",
        f"parent_rb_hash={parent_hash}",
        "verification=Valid",
    }
    for line in log.splitlines():
        _, event, fields = line.partition(message)
        if event and required.issubset(fields.split()):
            return
    raise AssertionError(
        f"No valid certificate event for RB slot {rb_slot}, EB slot {eb_slot}, parent {parent_hash}"
    )


def verify_arm(bundle: Path, arm: str, audit, cardano_cli: Path | None):
    path = bundle / arm
    record = json.loads((path / "record.json").read_text())
    positions = json.loads((path / "verify-final.json").read_text())
    release = json.loads((path / "release-evidence.json").read_text())
    adoption = json.loads((path / "haskell-adoption.json").read_text())
    parent_forge = json.loads((path / "haskell-parent-forge.json").read_text())
    assert record["target_eb_hash"] == release["EB_hash"]
    assert record["target_parent_rb_hash"] == release["parent_hash"]
    assert record["V_txid"] == release["V_txid"]
    signed_ids = json.loads((path / "signed-txid-check.json").read_text())
    for role in ("A", "V"):
        assert signed_ids[role] == record[f"{role}_txid"]
        if cardano_cli is not None:
            raw = subprocess.check_output(
                [
                    str(cardano_cli), "dijkstra", "transaction", "txid",
                    "--tx-file", str(path / f"{role}.signed"),
                ],
                text=True,
            ).strip()
            actual = json.loads(raw)["txhash"] if raw.startswith("{") else raw
            assert actual == record[f"{role}_txid"], (arm, role, actual)

    for node in ("node1", "node2", "node3"):
        observed = positions[node]
        snap = observed["snapshot"]
        assert snap["tip_hash"] == record["recorded_tip_hash"]
        assert snap["tip_block"] == record["recorded_tip_block"]
        assert snap["complete_history"] and not snap["incomplete_append"]
        assert not snap["tip_snapshot_lag"]
        line = adoption[node]["raw_log_line"]
        obj = json.loads(line)
        assert obj["data"]["newtip"].split("@")[0] == snap["tip_hash"]
        assert "AddedToCurrentChain" in line or "SwitchedToAFork" in line
        assert observed["occurrences"] == positions["node1"]["occurrences"]
        assert observed["target"] == positions["node1"]["target"]

    data = (path / "canonical-blocks.cborseq").read_bytes()
    assert len(data) == record["canonical_cbor_bytes"]
    blocks = []
    pos = 0
    while pos < len(data):
        end = audit.pipeline.cbor_skip(data, pos)
        assert end <= len(data) and end > pos
        blocks.append(audit.parse_block(data[pos:end]))
        pos = end
    assert pos == len(data)
    assert len(blocks) == record["canonical_block_count"]
    assert len(blocks) == record["recorded_tip_block"] + 1
    assert blocks[-1]["hash"].hex() == record["recorded_tip_hash"]
    for index, block in enumerate(blocks):
        assert block["block_no"] == index
        if index:
            assert block["parent"] == blocks[index - 1]["hash"]

    target_slot = record["target_rb_slot"]
    target = next(block for block in blocks if block["slot"] == target_slot)
    target_index = target["block_no"]
    assert target["net_rs"]
    assert target["parent"].hex() == record["target_parent_rb_hash"]
    assert blocks[target_index - 1]["announcement"].hex() == record["target_eb_hash"]
    forge = json.loads(parent_forge["raw_log_line"])["data"]
    assert parent_forge["node"] == ("node2" if arm == "attack" else "node3")
    assert forge["kind"] == "TraceForgedBlock"
    assert forge["slot"] == record["target_eb_slot"]
    assert forge["block"] == record["target_parent_rb_hash"]
    assert forge["blockNo"] == target_index - 1
    assert target["certificate"] == (arm == "control")
    assert target["hash"].hex() == positions["node1"]["target"]["hash"]
    assert positions["node1"]["target"]["certificate_present"] == target["certificate"]

    body = (path / "target-eb-manifest.cbor").read_bytes()
    closure = (path / "target-eb-closure.cborseq").read_bytes()
    bounds = (path / "target-eb-bounds.bin").read_bytes()
    assert audit.hash_bytes(body).hex() == record["target_eb_hash"]
    entries = audit.manifest_items(body)
    offsets = [0]
    for _, size in entries:
        offsets.append(offsets[-1] + size)
    assert bounds == b"".join(i.to_bytes(4, "big") for i in offsets)
    assert len(closure) == offsets[-1]
    eb_ids = []
    for index, (wire_id, size) in enumerate(entries):
        raw = closure[offsets[index] : offsets[index + 1]]
        assert len(raw) == size and audit.hash_bytes(raw) == wire_id
        eb_ids.append(ledger_id(audit, raw))
    assert len(eb_ids) == record["target_eb_tx_count"]
    assert eb_ids.index(record["V_txid"]) == record["V_target_eb_index"]
    assert record["A_txid"] not in eb_ids

    for role in ("A", "V"):
        wanted = record[f"{role}_txid"]
        occurrences = positions["node1"]["occurrences"][role]
        assert len(occurrences) == 1
        found = occurrences[0]
        block = blocks[found["block_no"]]
        assert block["slot"] == found["slot"] and block["hash"].hex() == found["hash"]
        if found["stage"] == "inline":
            assert ledger_id(audit, block["inline"][found["index"]]) == wanted
        elif found["stage"] == "certified_EB":
            assert block is target and target["certificate"]
            assert found["EB_hash"] == record["target_eb_hash"]
            assert eb_ids[found["index"]] == wanted
        else:
            raise AssertionError(f"unexpected stage: {found['stage']}")
    order = ("A", "V") if arm == "attack" else ("V", "A")
    found = positions["node1"]["occurrences"]
    assert found[order[0]][0]["block_no"] < found[order[1]][0]["block_no"]
    assert record["recorded_tip_block"] >= max(
        found["A"][0]["block_no"], found["V"][0]["block_no"]
    ) + 10

    log = (path / "piranha.log").read_text(errors="replace")
    produced = f"produced block node_id=node-0 point={target_slot}/{target['hash'].hex()[:16]}"
    assert produced in log
    if arm == "attack":
        check_certificate_event(log, target_slot, record["target_eb_slot"], record["target_parent_rb_hash"])
    else:
        assert "generated transaction node_id=node-0 tx_count=1" in log
        assert "RB applied with cert for parent's announced EB" in log
    print(
        f"{arm}: VERIFIED, tip block {record['recorded_tip_block']}, "
        f"A block {found['A'][0]['block_no']}, V block {found['V'][0]['block_no']}, "
        f"certificate={target['certificate']}"
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--repo",
        type=Path,
        default=Path(__file__).resolve().parents[4],
        help="checkout containing proto-devnet/scripts/interop_audit.py",
    )
    parser.add_argument(
        "--cardano-cli",
        type=Path,
        help="optional Leios cardano-cli binary to recheck signed fixture txids",
    )
    args = parser.parse_args()
    bundle = Path(__file__).resolve().parent
    check_checksums(bundle)
    audit = load_audit(args.repo)
    verify_arm(bundle, "attack", audit, args.cardano_cli)
    verify_arm(bundle, "control", audit, args.cardano_cli)


if __name__ == "__main__":
    main()
