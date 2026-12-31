#!/usr/bin/env python3
"""Trusted review orchestration shared by Claude and the legacy Codex workflow."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import urlencode

HERE = Path(__file__).resolve().parent
SHA = re.compile(r"[0-9a-f]{40}")
REVIEWER = os.environ.get("REVIEWER", "codex")
if REVIEWER not in {"claude", "codex"}:
    raise ValueError("Unknown reviewer")
BOT = "github-actions[bot]"


def api(endpoint, payload=None, pages=False):
    args = ["gh", "api", endpoint]
    if pages:
        args += ["--paginate", "--slurp"]
    if payload is not None:
        args += ["--method", "POST", "--input", "-"]
    result = subprocess.run(args, input=json.dumps(payload) if payload is not None else None,
                            text=True, capture_output=True, check=True)
    data = json.loads(result.stdout)
    return [item for page in data for item in page] if pages else data


def endpoint(suffix):
    return f"repos/{os.environ['GITHUB_REPOSITORY']}/{suffix}"


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a") as stream:
        for key, value in values.items():
            stream.write(f"{key}={value}\n")


def status(head, state, description):
    api(endpoint(f"statuses/{head}"), {
        "state": state, "context": f"{REVIEWER}-review", "description": description,
        "target_url": f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}",
    })


def signal_pr(event, actors):
    """Resolve the request using GitHub metadata only, never workflow artifacts."""
    run = event["workflow_run"]
    repo = os.environ["GITHUB_REPOSITORY"]
    if (event["action"] != "completed" or run["conclusion"] != "success"
            or run["event"] != "pull_request"
            or run["path"] != ".github/workflows/claude-review-request.yaml"
            or (run.get("head_repository") or {}).get("full_name") != repo):
        return None
    for actor in (run["actor"], run.get("triggering_actor") or run["actor"]):
        if actor["type"] != "User":
            return None
        actors.add(actor["login"])
    matches = run.get("pull_requests") or []
    if not matches:
        # GitHub sometimes omits the association. Never guess from a SHA alone.
        owner = repo.split("/")[0]
        query = urlencode({"state": "open", "head": f"{owner}:{run['head_branch']}"})
        matches = api(endpoint(f"pulls?{query}"), pages=True)
    if len(matches) != 1:
        print("::notice::No unique open PR for this run")
        return None
    return matches[0]["number"]


def automatic_pr(pr):
    return (not pr["draft"] and
            (pr["head"].get("repo") or {}).get("full_name") == os.environ["GITHUB_REPOSITORY"])


def gate():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    kind = os.environ["GITHUB_EVENT_NAME"]
    requested = kind in {"issue_comment", "workflow_dispatch"}
    actors = {os.environ["GITHUB_ACTOR"], os.environ["GITHUB_TRIGGERING_ACTOR"]}
    if (REVIEWER == "claude" and
            os.environ["GITHUB_REF"] != "refs/heads/" + event["repository"]["default_branch"]):
        return
    if kind == "workflow_run" and REVIEWER == "claude":
        number = signal_pr(event, actors)
        if number is None:
            return
    elif event["sender"]["type"] == "Bot":
        return
    elif kind == "issue_comment":
        if not event.get("issue", {}).get("pull_request") or not re.match(
                rf"^@{REVIEWER} review(?:\s|$)", event["comment"]["body"], re.I):
            return
        number = event["issue"]["number"]
        if REVIEWER == "claude":
            actors.add(event["comment"]["user"]["login"])
    elif kind == "workflow_dispatch" and REVIEWER == "claude":
        number = event["inputs"]["pr"]
    elif REVIEWER == "codex" and "pull_request" in event:
        number = int(event["pull_request"]["number"])
    else:
        return
    if not re.fullmatch(r"[1-9][0-9]*", str(number)):
        raise ValueError("Invalid PR number")
    # Check both the original actor and the re-run actor before spending API credit.
    for actor in actors:
        permission = api(endpoint(f"collaborators/{actor}/permission"))["permission"]
        if permission not in {"admin", "write", "maintain"}:
            print("::notice::Review requires repository write access")
            return
    pr = api(endpoint(f"pulls/{number}"))
    if pr["state"] != "open" or (not requested and not automatic_pr(pr)):
        return
    head, base = pr["head"]["sha"], pr["base"]["sha"]
    if kind == "workflow_run":
        run = event["workflow_run"]
        if head != run["head_sha"] or pr["head"]["ref"] != run["head_branch"]:
            print("::notice::PR has moved since the triggering run")
            return
    if not SHA.fullmatch(head) or not SHA.fullmatch(base):
        raise ValueError("Invalid commit SHA")
    output(pr=number, head=head, base=base)
    if REVIEWER == "codex" and os.environ["HAS_KEY"] != "true":
        raise RuntimeError("Set the OPENAI_API_KEY Actions secret before enabling Codex review")
    output(ready="true", requested=str(requested).lower())
    status(head, "pending", f"{REVIEWER.capitalize()} review is queued")
    if kind == "issue_comment":
        # Acknowledgment is cosmetic. PR comment reactions can be denied even
        # when the token can read the PR and publish its commit status.
        try:
            api(endpoint(f"issues/comments/{int(event['comment']['id'])}/reactions"), {"content": "eyes"})
        except subprocess.CalledProcessError:
            print("::warning::Could not acknowledge the request; continuing the review")


def git(*args, check=True):
    return subprocess.run(["git", "-C", "source", "-c", "core.hooksPath=/dev/null",
                           "-c", "core.fsmonitor=false", *args],
                          text=True, capture_output=True, check=check)


def previous_head(reviews, base):
    marker = re.compile(rf"<!-- {REVIEWER}-review head=({SHA.pattern}) base=({SHA.pattern}) -->")
    for review in reversed(reviews):
        if review.get("user", {}).get("login") == BOT:
            match = marker.search(review.get("body") or "")
            if match and match[2] == base:
                return match[1]
    return None


def current_pr(pr, head, base):
    return (pr["state"] == "open" and pr["head"]["sha"] == head and pr["base"]["sha"] == base
            and (os.environ["REQUESTED"] == "true" or automatic_pr(pr)))


def prepare():
    number, head, base = os.environ["PR"], os.environ["HEAD"], os.environ["BASE"]
    pr = api(endpoint(f"pulls/{number}"))
    if not current_pr(pr, head, base):
        output(state="stale")
        return
    reviews = api(endpoint(f"pulls/{number}/reviews?per_page=100"), pages=True)
    comments = api(endpoint(f"pulls/{number}/comments?per_page=100"), pages=True)
    discussion = api(endpoint(f"issues/{number}/comments?per_page=100"), pages=True)
    last = previous_head(reviews, base)
    requested = os.environ["REQUESTED"] == "true"
    if not requested and last == head:
        output(state="already-reviewed")
        return
    exclusions = json.loads((HERE / "exclude.json").read_text())
    pathspecs = ["--", ".", *exclusions]
    diff_args = ["diff", "--no-ext-diff", "--no-textconv", "--no-color"]
    diff = git(*diff_args, f"{base}...{head}", *pathspecs).stdout
    work = Path("review-input")
    work.mkdir(exist_ok=True)
    (work / "pr.diff").write_text(diff)
    mode = "full"
    if not requested and last and git("merge-base", "--is-ancestor", last, head, check=False).returncode == 0:
        # Re-merge diffs include conflict resolutions, without re-reviewing base merges.
        delta = git("log", "--no-ext-diff", "--no-textconv", "--no-color", "--first-parent",
                    "--diff-merges=remerge", "--format=commit %H%n%B", "-p", f"{last}..{head}", *pathspecs).stdout
        (work / "new-commits.patch").write_text(delta)
        mode = "incremental"
    else:
        (work / "new-commits.patch").write_text("Full review: use pr.diff.\n")
    if REVIEWER == "claude":
        # Preserve the selected-patch limit even when the full PR is larger.
        patch = work / ("new-commits.patch" if mode == "incremental" else "pr.diff")
        size = patch.stat().st_size
        if not diff or not size:
            output(state="empty")
            return
    else:
        size = sum((work / name).stat().st_size for name in ("pr.diff", "new-commits.patch"))
    if size > 2_000_000:
        raise RuntimeError("Review diff exceeds 2 MB; split this PR or review it manually")
    (work / "pr-claims.md").write_text(json.dumps({
        "title": pr["title"], "body": pr["body"],
        "commits": git("log", "--format=%H%n%B", f"{last if mode == 'incremental' else base}..{head}").stdout,
    }, indent=2))
    (work / "previous-comments.json").write_text(json.dumps({
        "reviews": reviews, "inline_comments": comments, "discussion": discussion,
    }, indent=2))
    (work / "scope.json").write_text(json.dumps({"mode": mode, "head": head, "base": base}))
    output(state="review", mode=mode)


def changed_lines(patch):
    """Return commentable changed lines on both sides of a GitHub file patch."""
    allowed = set()
    old = new = None
    for line in patch.splitlines():
        match = re.match(r"^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@", line)
        if match:
            old, new = map(int, match.groups())
        elif old is not None:
            if line.startswith("+"):
                allowed.add(("RIGHT", new))
                new += 1
            elif line.startswith("-"):
                allowed.add(("LEFT", old))
                old += 1
            elif line.startswith(" "):
                old += 1
                new += 1
    return allowed


def validate_prose(value, limit):
    if not isinstance(value, str) or not value.strip() or len(value.split()) > limit:
        raise ValueError("Review text is empty or too long")
    if re.search(r"\bP[0-3]\b", value, re.I) or "<!--" in value:
        raise ValueError("Use high/medium labels and no hidden markers")


def inline_comment(item, allowed):
    if not isinstance(item, dict) or set(item) != {"severity", "path", "line", "side", "title", "body"}:
        raise ValueError("Invalid finding fields")
    if item["severity"] not in ("high", "medium"):
        raise ValueError("Only high and medium findings are accepted")
    path, side, line = item["path"], item["side"], item["line"]
    if not isinstance(path, str) or not isinstance(side, str) or type(line) is not int:
        raise ValueError("Invalid finding location")
    if (side, line) not in allowed.get(path, ()):
        raise ValueError("Finding must target a changed line in the current PR")
    validate_prose(item["title"], 15)
    validate_prose(item["body"], 90)
    return {"path": path, "line": line, "side": side,
            "body": f"**{item['severity']} — {item['title']}**\n\n{item['body']}"}


def validate(result, files):
    if not isinstance(result, dict) or set(result) != {"summary", "findings"}:
        raise ValueError("Review must contain summary and findings")
    validate_prose(result["summary"], 100)
    findings = result["findings"]
    if not isinstance(findings, list) or len(findings) > 10:
        raise ValueError("Expected at most ten findings")
    allowed = {f["filename"]: changed_lines(f.get("patch") or "") for f in files}
    comments = []
    for index, item in enumerate(findings, 1):
        try:
            comments.append(inline_comment(item, allowed))
        except ValueError as exc:
            print(f"::warning::Skipped finding {index}. {exc}")
    if findings and not comments:
        raise ValueError("No submitted finding passed validation")
    return comments


class IncompleteReview(RuntimeError):
    """Some findings were published, but the reviewed head must remain retryable."""


def publish():
    number, head, base = os.environ["PR"], os.environ["HEAD"], os.environ["BASE"]
    try:
        pr = api(endpoint(f"pulls/{number}"))
        if not current_pr(pr, head, base):
            print("::notice::PR changed or closed; discarding stale review")
            status(head, "success", "Review superseded by a PR update")
            return
        if os.environ["REVIEW_RESULT"] != "success":
            raise RuntimeError("Review job failed; inspect its Actions log")
        state = os.environ["PREPARE_STATE"]
        if state in {"already-reviewed", "stale", "empty"}:
            status(head, "success", "No additional review required")
            return
        if state != "review":
            raise RuntimeError("Review preparation did not complete")
        run_id = os.environ["GITHUB_RUN_ID"]
        run_marker = f"<!-- {REVIEWER}-review run={run_id} -->"
        partial_marker = f"<!-- {REVIEWER}-review partial-run={run_id} -->"
        reviews = api(endpoint(f"pulls/{number}/reviews?per_page=100"), pages=True)
        for review in reviews:
            if review.get("user", {}).get("login") != BOT:
                continue
            body = review.get("body") or ""
            if partial_marker in body:
                raise IncompleteReview("Incomplete review already posted by this run")
            if run_marker in body:
                status(head, "success", "Review already posted by this run")
                return
        if os.environ["REQUESTED"] != "true" and previous_head(reviews, base) == head:
            status(head, "success", "This head was already reviewed")
            return
        raw = os.environ["REVIEW_JSON"]
        if len(raw) > 100_000:
            raise ValueError("Review output exceeds 100 KB")
        result = json.loads(raw)
        files = api(endpoint(f"pulls/{number}/files?per_page=100"), pages=True)
        comments = validate(result, files)
        total = len(result["findings"])
        skipped = total - len(comments)
        if skipped:
            # The model summary may repeat rejected claims. Only complete reviews advance previous_head.
            summary = (f"**Incomplete review.** Skipped {skipped} of {total} findings because they failed validation. "
                       f"Request a new review with `@{REVIEWER} review`.")
            markers = partial_marker
        else:
            summary = result["summary"]
            markers = f"<!-- {REVIEWER}-review head={head} base={base} -->\n{run_marker}"
        # One atomic review contains the summary, inline comments, and retry marker.
        # No automatic POST retry: a rerun checks the marker after an uncertain response.
        body = (f"{REVIEWER.capitalize()} {os.environ['REVIEW_MODE']} review: {len(comments)} high/medium finding(s).\n\n"
                f"{summary}\n\nStatic review; tests were not executed.\n\n{markers}")
        current = api(endpoint(f"pulls/{number}"))
        if not current_pr(current, head, base):
            status(head, "success", "Review superseded by a PR update")
            return
        api(endpoint(f"pulls/{number}/reviews"), {
            "commit_id": head, "event": "COMMENT", "body": body, "comments": comments,
        })
        if skipped:
            raise IncompleteReview(f"Incomplete review posted. Skipped {skipped} of {total} findings.")
        status(head, "success", "Review posted; see PR comments")
    except IncompleteReview:
        status(head, "failure", f"Incomplete review. Request a new review with @{REVIEWER} review.")
        raise
    except Exception:
        status(head, "failure", "Review failed; inspect the Actions log")
        raise


if __name__ == "__main__":
    {"gate": gate, "prepare": prepare, "publish": publish}[sys.argv[1]]()
