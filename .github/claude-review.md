# Claude pull request reviews

## Running a review

Opening, reopening, updating or marking a non-draft pull request ready for
review starts `claude-review-request` for human contributors on branches in
this repository. GitHub only starts a `pull_request` workflow when the pull
request has no merge conflicts. Check the `claude-review` commit status for
the actual review result. A successful request alone only signals the reviewer.

For a full review, a maintainer with write access can post `@claude review` as
a new top-level pull request comment, or choose **Actions → claude-review →
Run workflow**, select the default branch and enter the PR number. Explicit
requests can include forks and drafts. The commenter, original actor and
anyone rerunning a job must have write access. Bot requests are skipped.

Claude posts one GitHub review with a summary and up to ten verified high
or medium inline findings. Subsequent automatic runs review changes since
the last completed review on the same base. A changed base or missing
ancestor starts a full review. The first run after migration uses a full
review because the old summary comments did not record the base commit.
An empty or already reviewed diff is skipped. The selected patch is limited
to 2 MB. This is a static review. It does not run tests or grant approval.

If only some findings pass validation, Claude posts those comments and
reports how many it skipped. The workflow and commit status show a failure
to flag the incomplete review. The Actions log explains each rejection.
The next automatic review still starts from the last completed review.
To retry, start a new run with `@claude review` or **Run workflow**.
Replaying the same run preserves the failure without duplicating comments.

## Trust boundaries

The request workflow has no checkout, token permissions, or secret references.
The `workflow_run` listener must be on the default branch before it can run.
It uses only GitHub event and API data from the request. It never uses the
earlier run's files, caches, artifacts or outputs.

1. The gate checks the initiating workflow path, event, result, actors and head
   repository. It requires a unique PR association or resolves the exact source
   branch, then checks the open PR's repository, branch and head commit.
2. The analysis job checks out trusted scripts and `REVIEW.md` at
   `github.workflow_sha`. Only this job receives the Anthropic key. The GitHub
   token has read permissions only. Claude inspects `source/` as untrusted data
   with read-only tools. It returns structured findings.
3. On a fresh runner, the publisher checks the result against the live diff
   and verifies the base and head again before posting one `COMMENT` review.
   It has no Anthropic key or PR checkout. Missing or malformed output and
   nonempty lists with no valid findings fail without posting a review.
   Duplicate runs and superseded results are discarded.

The controller, output schema and exclusions in `codex-review/` are shared.
Claude uses `REVIEWER=claude`. The Codex review workflow remains disabled.

## Configuration

Set the Actions secret `ANTHROPIC_API_KEY` to an organization-owned Anthropic
Console key. The existing key is named **RedTeam-CI**. Never put its value in
source, comments or command arguments. Set `CLAUDE_REVIEW_MODEL` to override
`claude-opus-5`. The analysis job checks API authentication and model access.

The default-branch check applies to this workflow. Repository secrets remain
available to other eligible workflows. To restrict the key independently,
configure a GitHub environment limited to the default branch, reference it
only from the analysis job and move the key there. Protect changes to the
workflow and controller with required reviews.

Run the Claude controller tests locally without credentials or network access.

```sh
python3 -B -m unittest discover -s .github/codex-review -p 'test_claude.py'
```
