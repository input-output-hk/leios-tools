#!/usr/bin/env python3
#Block	Slot	Time (UTC)	Txs	Body size (bytes)	Hash	Votes (%)	Signed (%)	Cert	EB references / resolved txs size (bytes)	Skipped EB references size (bytes)
#91,275	2,027,309	2026-09-30 11:08:29 UTC	1,987	74	2645cf13f2…8e292a	—	81%	✓	—	405,348 B
#91,274	2,027,294	2026-09-30 11:08:14 UTC	1,064	74	79f5987f58…04b686	93%	84%	✓	100 / 71,535 B	—
#91,273	2,027,278	2026-09-30 11:07:58 UTC	436	87,641	bebab63652…e1c261	95%	—	—	200 / 38,307 B	—
#
# Semantics (see README / task description):
#   * A tick (✓) in the certification column of a row for block N means that
#     the *previous* block (N-1) has been certified.
#   * The certification percentage of a certified block N is that block's own
#     `vote-%`. The vote-% of a non-certified block is meaningless and ignored.
#   * The `tx-count` of a row that carries a tick belongs to the *previous*
#     block (N-1) and is added to that block's tx-count. This keeps every
#     transaction counted exactly once.
#   * A block's slot span equals `slot(next block) - slot(this block)`.
#     Because the slot of the block *after* the latest known block is unknown,
#     no range may end on the latest known block number.

import argparse
import datetime as dt
from dataclasses import dataclass

security_slots = 14

@dataclass
class Block:
    block_no: int
    slot: int
    tx_count: int
    vote_pct: float | None      # this block's own vote-%, or None
    has_tick: bool              # certification column carried a tick
    has_eb: bool                # this block has eb (which may be later certified or not)
    time: dt.datetime | None    # block-time-UTC, for per-minute rates (or None)


# --------------------------------------------------------------------------- #
# Parsing helpers
# --------------------------------------------------------------------------- #
def _parse_int(value: str) -> int:
    """Parse an integer that may use commas as thousands separators."""
    return int(value.strip().replace(",", "").replace(" ", ""))


def _parse_vote(value: str) -> float | None:
    """Parse a vote percentage like '79%' -> 79.0. Returns None for '—'/blank."""
    value = value.strip().replace("%", "").replace(",", "")
    if not value:
        return None
    try:
        return float(value)
    except ValueError:
        return None


def _parse_time(value: str) -> dt.datetime | None:
    """Parse a block-time-UTC cell with a trailing 'UTC' or ISO 'Z'."""
    v = value.strip().removesuffix("UTC").removesuffix("Z").strip()
    for fmt in ("%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"):
        try:
            return dt.datetime.strptime(v, fmt)
        except ValueError:
            pass
    return None


def _is_tick(value: str) -> bool:
    """True if the certification cell carries a tick (✓)."""
    return "✓" in value or value.strip().lower() in {"yes", "true", "y"}

def _is_eb_size(value: str) -> bool:
    """
       True if the value contains digits. This check effectively distinguishes
       between numeric values with suffixes (like KB or MB) and values,
       filled with some placeholder
    """
    return any(char.isdigit() for char in value.strip())

def _split_row(line: str) -> list[str]:
    """Split a data row. The file is tab-separated (numbers use ',' inside)."""
    if "\t" in line:
        return line.split("\t")
    # Fall back to two-or-more spaces when tabs were flattened.
    import re
    return re.split(r"\s{2,}", line.strip())


def _validate_block_sequence(blocks: list[Block]) -> None:
    """Reject duplicate or missing block numbers before statistics are computed."""
    numbers = sorted(block.block_no for block in blocks)
    duplicates = sorted({number for left, number in zip(numbers, numbers[1:]) if left == number})
    if duplicates:
        raise ValueError(
            "duplicate block numbers in input data: "
            + ", ".join(str(number) for number in duplicates)
        )

    gaps = [
        (left + 1, right - 1)
        for left, right in zip(numbers, numbers[1:])
        if right > left + 1
    ]
    if gaps:
        missing = ", ".join(
            str(start) if start == end else f"{start}–{end}"
            for start, end in gaps
        )
        raise ValueError(
            f"non-contiguous block sequence: missing block number(s) {missing} "
            f"within loaded range {numbers[0]}–{numbers[-1]}; "
            "input data may be malformed or incomplete"
        )


def load_blocks(path: str) -> list[Block]:
    """Load the CSV/TSV file into a list of Block records."""
    blocks: list[Block] = []
    with open(path, encoding="utf-8") as fh:
        for line_no, raw in enumerate(fh, start=1):
            line = raw.rstrip("\n")
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                continue
            fields = _split_row(line)
            if len(fields) != 11:
                raise ValueError(
                    f"line {line_no}: expected 11 fields, found {len(fields)}; "
                    "input data may be malformed or incomplete"
                )
            if fields[0].strip().lower() == "block":
                continue
            # Column layout:
            # 0 block-no | 1 slot-no | 2 time | 3 tx-count | 4 size |
            # 5 hash | 6 vote-% | 7 signed-% | 8 previous-block-certified
            # 9 eb-size-certified / eb-txs | 10 eb-size-skipped
            try:
                block_no = _parse_int(fields[0])
                slot = _parse_int(fields[1])
                tx_count = _parse_int(fields[3])
            except ValueError as error:
                raise ValueError(
                    f"line {line_no}: Block, Slot, and Txs must be integers; "
                    "input data may be malformed"
                ) from error
            vote_pct = _parse_vote(fields[6])
            has_tick = _is_tick(fields[8])
            has_eb = _is_eb_size(fields[9]) or _is_eb_size(fields[10])
            time = _parse_time(fields[2])
            blocks.append(Block(block_no, slot, tx_count, vote_pct, has_tick, has_eb, time))
    blocks.sort(key=lambda b: b.block_no)
    _validate_block_sequence(blocks)
    return blocks


# --------------------------------------------------------------------------- #
# Derived per-block model
# --------------------------------------------------------------------------- #
class Chain:
    """A processed view of the chain with per-block derived quantities."""

    def __init__(self, blocks: list[Block]):
        if not blocks:
            raise ValueError("no blocks loaded")
        self.blocks = sorted(blocks, key=lambda block: block.block_no)
        _validate_block_sequence(self.blocks)
        blocks = self.blocks
        self.by_no: dict[int, Block] = {b.block_no: b for b in blocks}
        self.min_block = blocks[0].block_no
        self.max_block = blocks[-1].block_no

        # accepted_tx[N] = txs attributed to block N.
        # A row's tx-count goes to (N-1) if that row carries a tick, else to N.
        self.accepted_tx: dict[int, int] = {b.block_no: 0 for b in blocks}
        for b in blocks:
            owner = b.block_no - 1 if b.has_tick else b.block_no
            self.accepted_tx.setdefault(owner, 0)
            self.accepted_tx[owner] += b.tx_count

        # certified[N] is True when block N+1 carries a tick.
        self.certified: dict[int, bool] = {}
        self.cert_vote: dict[int, float | None] = {}
        for b in blocks:
            if b.has_tick:
                prev = b.block_no - 1
                self.certified[prev] = True
                prev_block = self.by_no.get(prev)
                self.cert_vote[prev] = prev_block.vote_pct if prev_block else None

    def slot_of(self, block_no: int) -> int | None:
        """Slot of a block, or of the nearest higher block if it is missing."""
        blk = self.by_no.get(block_no)
        if blk is not None:
            return blk.slot
        higher = [b for b in self.blocks if b.block_no >= block_no]
        return higher[0].slot if higher else None

    def time_of(self, block_no: int) -> dt.datetime | None:
        """Time of a block, or of the nearest higher block if it is missing."""
        blk = self.by_no.get(block_no)
        if blk is not None:
            return blk.time
        higher = [b for b in self.blocks if b.block_no >= block_no]
        return higher[0].time if higher else None

    # ---- the required range function ------------------------------------- #
    def range_stats(self, start: int, end: int) -> dict:
        """
        Compute statistics for the inclusive block range [start, end].

        Returns a dict with:
          start, end            -- effective (clamped) block range
          accepted_txs          -- total transactions attributed to the range
          slot_count            -- slot(end+1) - slot(start)
          tx_tempo              -- accepted_txs / slot_count  (tx per slot)
          slots_per_rb          -- slot_count / produced_rbs
          cert_count            -- number of certified blocks in the range
          non_voted             -- number of blocks that announced an EB, were not
                                   certified, and whose next block came at least
                                   security_slots later (so the miss is not
                                   explained by the Leios security window)
          avg_vote_pct          -- average certification % over certified blocks
        """
        # A range may not end on the latest known block (slot of next unknown).
        usable_max = self.max_block - 1
        start = max(start, self.min_block)
        end = min(end, usable_max)

        if start > end:
            return {}

        accepted_txs = sum(
            self.accepted_tx.get(n, 0) for n in range(start, end + 1)
        )

        slot_start = self.slot_of(start)
        slot_next = self.slot_of(end + 1)
        slot_count = (
            slot_next - slot_start
            if slot_start is not None and slot_next is not None
            else 0
        )

        eb_count = sum(
            1 for n in range(start, end + 1) if self.by_no.get(n).has_eb
        )
        cert_votes = [
            self.cert_vote[n]
            for n in range(start, end + 1)
            if self.certified.get(n) and self.cert_vote.get(n) is not None
        ]
        cert_count = sum(
            1 for n in range(start, end + 1) if self.certified.get(n)
        )
        non_voted = sum(
            1 for n in range(start, end + 1) if not self.certified.get(n) 
                and self.slot_of(n+1)-self.slot_of(n) >= security_slots
                and self.by_no.get(n).has_eb
        )
        non_voted_ratio = non_voted * 100.0 / eb_count if eb_count else None
        avg_vote = sum(cert_votes) / len(cert_votes) if cert_votes else None
        tx_tempo = accepted_txs / slot_count if slot_count else None
        slots_per_rb = slot_count / (end + 1 - start) if end + 1 - start > 0 else None

        # Wall-clock span of the range, same end+1 convention as slot_count, for
        # per-minute throughput rates.
        time_start = self.time_of(start)
        time_next = self.time_of(end + 1)
        minutes = (
            (time_next - time_start).total_seconds() / 60.0
            if time_start is not None and time_next is not None
            else None
        )
        per_min = (lambda x: x / minutes) if minutes else (lambda x: None)

        return {
            "start": start, "end": end, "accepted_txs": accepted_txs,
            "slot_count": slot_count, "tx_tempo": tx_tempo, "slots_per_rb": slots_per_rb,
            "cert_count": cert_count, "avg_vote_pct": avg_vote,
            "eb_count": eb_count, "non_voted": non_voted,
            "non_voted_ratio": non_voted_ratio,
            "minutes": minutes,
            "ann_per_min": per_min(eb_count),
            "cert_per_min": per_min(cert_count),
            "non_voted_per_min": per_min(non_voted),
        }


# --------------------------------------------------------------------------- #
# Reporting
# --------------------------------------------------------------------------- #
def _fmt(value, spec: str, dash: str = "n/a") -> str:
    return dash if value is None else format(value, spec)


def named_ranges(chain: Chain, attack_start: int, attack_end: int, post_attack: int):
    """The (description, start, end) ranges reported by the table and the stats."""
    ranges = [
        ("all", chain.min_block, chain.max_block),
        ("before attack", chain.min_block, attack_start - 1),
        ("during attack", attack_start, attack_end),
    ]
    if post_attack > 0:
        ranges += [("post-attack", attack_end + 1, min(attack_end + post_attack, chain.max_block))]
        ranges += [("after attack", attack_end + 1 + post_attack, chain.max_block)]
    else:
        ranges += [("after attack", attack_end + 1, chain.max_block)]
    return ranges


def build_table(chain: Chain, attack_start: int, attack_end: int, post_attack: int) -> str:
    usable_max = chain.max_block - 1

    header = (
        "| range | range-description | accepted-txs | slot-count "
        "| average-txs-per-slot | average-slots-per-rb | average-voting%-per-range"
        "| eb-count | eb-certified | non-voted | non-voted-ratio |"
    )
    sep = "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    lines = [header, sep]

    for description, start, end in named_ranges(chain, attack_start, attack_end, post_attack):
        stats = chain.range_stats(start, end)
        if stats == {}:
            continue
        rng = f"{stats['start']}–{stats['end']}"

        lines.append(
            "| {rng} | {desc} | {txs} | {slots} | {tempo} | {slotsrb} | {vote} | {ebs} | {ebcert} | {non_voted} | {non_voted_ratio} |".format(
                rng=rng,
                desc=description,
                txs=stats["accepted_txs"],
                slots=stats["slot_count"],
                tempo=_fmt(stats["tx_tempo"], ".4f"),
                slotsrb=_fmt(stats["slots_per_rb"], ".3f"),
                vote=_fmt(stats["avg_vote_pct"], ".2f") + (
                    "%" if stats["avg_vote_pct"] is not None else ""
                ),
                ebs=stats["eb_count"],
                ebcert=stats["cert_count"],
                non_voted=stats["non_voted"],
                non_voted_ratio=_fmt(stats["non_voted_ratio"], ".2f") + (
                    "%" if stats["non_voted_ratio"] is not None else ""
                ),
            )
        )

    note = (
        f"\n_Note: latest known block is {chain.max_block}; ranges are capped "
        f"at {usable_max} because the slot span of the last block is unknown._"
    )
    return "\n".join(lines) + "\n" + note


# --------------------------------------------------------------------------- #
# Per-phase rates (descriptive)
# --------------------------------------------------------------------------- #
def build_stats_section(chain: Chain, attack_start: int, attack_end: int, post_attack: int) -> str:
    """Per-phase certification rates and per-minute throughput (descriptive)."""
    phases: dict[str, dict] = {}
    for desc, start, end in named_ranges(chain, attack_start, attack_end, post_attack):
        if desc == "all":
            continue
        st = chain.range_stats(start, end)
        if st and st["eb_count"]:
            phases[desc] = st

    out = ["## Per-phase rates", ""]
    if not phases:
        return "\n".join(out + ["_No EB-bearing phase to analyse._"])

    out += [
        "| phase | min | cert/eb | cert-rate | cert/min "
        "| non-voted/eb | non-voted-ratio | non-voted/min |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for desc, st in phases.items():
        n = st["eb_count"]
        k = min(st["cert_count"], n)  # guard: a cert without a recorded EB size
        nv = st["non_voted"]
        out.append(
            f"| {desc} | {_fmt(st['minutes'], '.1f')} | {k}/{n} | {100 * k / n:.0f}% "
            f"| {_fmt(st['cert_per_min'], '.2f')} | {nv}/{n} | {100 * nv / n:.0f}% "
            f"| {_fmt(st['non_voted_per_min'], '.2f')} |"
        )
    out += [
        "",
        "**Legend:** min = wall-clock minutes spanned by the phase "
        "(time(end+1) − time(start)); cert/eb = certified EBs ÷ announced EBs; "
        "cert-rate = that fraction; cert/min = certified EBs per minute; "
        "non-voted-ratio = EBs left uncertified past the 14-slot security window "
        "÷ announced EBs; non-voted/min = those per minute.",
        "",
    ]
    return "\n".join(out)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Compute Leios block-certification attack statistics."
    )
    parser.add_argument("csv", help="path to the block-certification CSV/TSV file")
    parser.add_argument("attack_start", type=int, help="first attacked block-no (inclusive)")
    parser.add_argument("attack_end", type=int, help="last attacked block-no (inclusive)")
    parser.add_argument("post_attack", type=int, help="number of blocks for post-attack period (0 if none)")
    args = parser.parse_args(argv)

    try:
        blocks = load_blocks(args.csv)
        chain = Chain(blocks)
    except (OSError, ValueError) as error:
        parser.error(str(error))

    print(build_table(chain, args.attack_start, args.attack_end, args.post_attack))
    print()
    print(build_stats_section(chain, args.attack_start, args.attack_end, args.post_attack))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
