"""Trusted post-CI review. Run only from the trusted base with the pinned engine."""

import base64
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import resource
import sys
import urllib.parse

REPO = "alliecatowo/lumen"
MODEL = "claude-sonnet-5-5"
DIGEST = "6bdd563327972511be76340173825ee94fcf5b2fc6271f631693235a31f45986"
UI_DIGESTS = {
    "present.py": "2aa54c89fea054b9a7f36b5087c0d47d44ee873558b617bab9fdcac4eaa3f5f9",
    "context.py": "79e48a2c35576bbbae4d9a302fac8fdbd418dc443a504ec33b1b6d72abc892d2",
}
OUTPUT_LIMIT = 768
MAX_PATCH_BYTES = 12000
MAX_FILES = 64
MAX_REQUEST_BYTES = 24000
MAX_PAYLOAD_BYTES = 48000
CI_NAME = "CI"
REVIEW_MARKER = re.compile(r"<!-- approvabot:([0-9]+):([0-9a-f]{40}):([0-9a-f]{40}) -->")
FINDING_MARKER = re.compile(r"<!-- approvabot-finding:([0-9a-f]{16}) -->")
CONTRACT = """
Additional output contract:
- Also include "reviewed_base_sha" matching base_sha.
- Report at most 3 findings, most severe first, one per root cause. Report a defect only
  when you can name the input or state that triggers it and the wrong result. Do not report
  praise, restatements of the change, style preferences or guesses about code you cannot see.
- severity: critical = exploitable or irreversible loss. high = wrong result on a normal path
  or a security regression. medium = real defect on an uncommon path. low = small concrete
  improvement. info = note that needs no change. Only critical and high block.
- Cite the line an author would edit. evidence: that line's code without its "R<n>: +" or
  "L<n>: -" prefix.
- Write complete sentences. summary: at most two, saying what changed and the main risk.
  title: under 80 characters. description: at most two, giving trigger and consequence.
  recommendation: one.
- A finding may add "suggestion": {"original": "...", "replacement": "..."} only when replacing
  that single RIGHT line fully fixes it. original is the exact whole line with its indentation.
  Omit suggestion when unsure.
"""


def require(ok):
    if not ok:
        raise ValueError("Review constraint failed")


def verify_engine(root):
    """Check the published Python package manifest before importing any engine code."""
    digest = hashlib.sha256()
    for item in sorted(root.rglob("*")):
        require(not item.is_symlink())
        if item.is_file():
            data = item.read_bytes()
            digest.update(item.relative_to(root).as_posix().encode() + b"\0")
            digest.update(str(len(data)).encode() + b"\0" + data)
    require(digest.hexdigest() == DIGEST)
    ui = root.parents[1] / ".github/approvabot"
    for name, expected in UI_DIGESTS.items():
        module = ui / name
        require(not module.is_symlink() and hashlib.sha256(module.read_bytes()).hexdigest() == expected)
    sys.path[:0] = [str(root.parent.resolve()), str(ui.resolve())]


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def call(host, method, path, headers, body=None, limit=65536):
    """Direct TLS requests only. No proxies, redirects, retries or response diagnostics."""
    conn = http.client.HTTPSConnection(host, timeout=30)
    try:
        conn.request(method, path, body=body, headers=headers)
        response = conn.getresponse()
        require(response.status == 200)
        data = response.read(limit + 1)
        require(len(data) <= limit)
        return json.loads(data, object_pairs_hook=unique)
    finally:
        conn.close()


def target(e):
    """Bind run, repository, workflow, base, PR and head before any I/O."""
    require(e["GITHUB_EVENT_NAME"] == "workflow_run" and e["GITHUB_RUN_ATTEMPT"] == "1")
    require(e["GITHUB_REPOSITORY"] == REPO and e["GITHUB_REPOSITORY_ID"] == e["TRUSTED_ID"])
    require(e["GITHUB_REF"] == "refs/heads/main" and e["GITHUB_REF_PROTECTED"] == "true")
    require(e["GITHUB_WORKFLOW_REF"] == REPO + "/.github/workflows/approvabot-pr.yml@refs/heads/main")
    number, head, base = e["PR"], e["HEAD_SHA"], e["BASE_SHA"]
    require(re.fullmatch(r"[1-9][0-9]{0,8}", number))
    require(head != base and all(re.fullmatch(r"[0-9a-f]{40}", s) for s in (base, head)))
    require(e["GITHUB_WORKFLOW_SHA"] == e["GITHUB_SHA"] == base)
    require(re.fullmatch(r"[1-9][0-9]{0,18}", e["CI_RUN"]))
    require(e["READ_TOKEN"] and re.fullmatch(r"[0-9]+", e["TRUSTED_ID"]))
    return int(number), head, base


def exchange(e):
    """Use the same GitHub OIDC exchange as the isolated manual smoke. No key fallback."""
    for key, pattern in (("TRUSTED_ID", r"[0-9]+"), ("BASE_SHA", r"[a-f0-9]{40}"),
                         ("ORG", r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}"),
                         ("RULE", r"fdrl_[a-zA-Z0-9_-]+"), ("ACCOUNT", r"svac_[a-zA-Z0-9_-]+"),
                         ("WORKSPACE", r"wrkspc_[a-zA-Z0-9_-]+")):
        require(re.fullmatch(pattern, e[key]))
    url = urllib.parse.urlsplit(e["ACTIONS_ID_TOKEN_REQUEST_URL"])
    require(url.scheme == "https" and not url.fragment)
    require(re.fullmatch(r"[a-z0-9.-]+\.actions\.githubusercontent\.com", url.netloc))
    require(url.path.startswith("/") and not url.path.startswith("//"))
    require("audience" not in urllib.parse.parse_qs(url.query, keep_blank_values=True))
    path = url.path + "?" + (url.query + "&" if url.query else "")
    path += urllib.parse.urlencode({"audience": "https://api.anthropic.com"})
    jwt = call(url.netloc, "GET", path, {"Authorization": "Bearer " + e["ACTIONS_ID_TOKEN_REQUEST_TOKEN"]})["value"]
    require(isinstance(jwt, str) and jwt.count(".") == 2)
    request = {"grant_type": "urn:ietf:params:oauth:grant-type:jwt-bearer",
               "assertion": jwt, "federation_rule_id": e["RULE"], "organization_id": e["ORG"],
               "service_account_id": e["ACCOUNT"], "workspace_id": e["WORKSPACE"]}
    grant = call("api.anthropic.com", "POST", "/v1/oauth/token",
                 {"Content-Type": "application/json"}, json.dumps(request).encode())
    require(grant["token_type"].lower() == "bearer")
    require(re.fullmatch(r"sk-ant-oat01-[^\s]+", grant["access_token"]))
    require(type(grant["expires_in"]) is int and 0 < grant["expires_in"] <= 3600)
    require(grant["scope"] in ("workspace:developer", "workspace:inference"))
    return grant["access_token"]


def github(e, number, head, base):
    from claude_review_gate.github_api import GitHubReadOnlyClient

    prefix = "/repos/" + REPO
    compare = f"{prefix}/compare/{base}...{head}"

    def get(request, timeout):
        path = request.selector
        require(request.get_method() == "GET" and path in (f"{prefix}/pulls/{number}", compare))
        data = call("api.github.com", "GET", path, dict(request.header_items()), limit=524288)
        if path == compare:
            require(data["base_commit"]["sha"] == base and data["commits"][-1]["sha"] == head)
            require(data["total_commits"] == len(data["commits"]))
            # Old line numbers belong to the merge base, which can be older than base.
            client.merge_base = (data.get("merge_base_commit") or {}).get("sha") or ""
        return 200, json.dumps(data).encode()

    client = GitHubReadOnlyClient(e["READ_TOKEN"], opener=get)
    return client


def base_reader(e, commit):
    """Read one merged file as text. Context is optional, so any failure only leaves it out."""
    def read(name):
        path = f"/repos/{REPO}/contents/{urllib.parse.quote(name)}?ref={commit}"
        try:
            data = call("api.github.com", "GET", path,
                        {"Authorization": "Bearer " + e["READ_TOKEN"], "User-Agent": "ApprovaBot"}, limit=262144)
            require(data["type"] == "file" and data["encoding"] == "base64")
            return base64.b64decode(data["content"]).decode()
        except (ValueError, KeyError, TypeError, OSError, http.client.HTTPException):
            return None
    return read


def snapshot(client, e, number, head, base):
    from claude_review_gate.policy import context_from_github_event

    data = client.get_pull_request(REPO, number)
    require(data["number"] == number and data["state"] == "open" and data["merged"] is False)
    require(data["base"]["ref"] == "main" and data["base"]["sha"] == base)
    require(data["head"]["sha"] == head and type(data["draft"]) is bool)
    for key in ("head", "base"):
        repo = data[key]["repo"]
        require(repo["full_name"] == REPO and str(repo["id"]) == e["TRUSTED_ID"])
        require(repo["fork"] is False and repo["private"] is False)
    for field in ("changed_files", "additions", "deletions"):
        require(type(data[field]) is int and data[field] >= 0)
    require(0 < data["changed_files"] <= MAX_FILES)
    # Minimize data sent to the reviewer. Ignore title, body, labels and comments.
    return context_from_github_event(
        "workflow_run", REPO, {"pull_request": dict(data, title="", body="")}
    )


def green(e, api):
    head = e["HEAD_SHA"]
    # Any unfamiliar policy or classic branch protection leaves approvals to humans.
    rules = api("/rules/branches/main")
    if {r["type"] for r in rules} != {"deletion", "non_fast_forward", "required_status_checks"}:
        return False
    required = {"Formatting", "Clippy", "Check (ubuntu-latest)", "Test (ubuntu-latest)"}
    checks = [c for r in rules if r["type"] == "required_status_checks"
              for c in r["parameters"]["required_status_checks"]]
    if len(checks) != len(required) or {c["context"] for c in checks} != required:
        return False
    if any(c.get("integration_id") for c in checks):
        return False
    run = api(f"/actions/runs/{int(e['CI_RUN'])}")
    if (run["workflow_id"] != 234056669 or run["path"] != ".github/workflows/ci.yml"
            or run["event"] != "pull_request" or run["status"] != "completed"
            or run["conclusion"] != "success" or run["head_sha"] != head
            or str(run["id"]) != e["CI_RUN"] or len(run["pull_requests"]) != 1
            or run["head_repository"]["full_name"] != "alliecatowo/lumen"
            or str(run["head_repository"]["id"]) != e["GITHUB_REPOSITORY_ID"]):
        return False
    pair = run["pull_requests"][0]
    if str(pair["number"]) != e["PR"] or pair["head"]["sha"] != head or pair["base"]["sha"] != e["BASE_SHA"]:
        return False
    jobs = api(f"/actions/runs/{int(run['id'])}/jobs?per_page=100")["jobs"]
    scoped = [j for j in jobs if j["name"] in required]
    return (len(scoped) == len(required) and {j["name"] for j in scoped} == required
            and all(j["conclusion"] == "success" and j["head_sha"] == head
                    and j["run_attempt"] == run["run_attempt"] for j in scoped))


def history(e):
    """Verify the CI run and required checks before acquiring any provider token."""
    from present import History

    def get(path):
        return call("api.github.com", "GET", "/repos/" + REPO + path,
                    {"Authorization": "Bearer " + e["READ_TOKEN"], "User-Agent": "ApprovaBot"},
                    limit=2097152)

    require(green(e, get))
    main = get("/branches/main")
    require(main["protected"] is True and main["commit"]["sha"] == e["BASE_SHA"])
    # A proposed workflow replacement cannot certify itself.
    def workflow_sha(sha):
        return get("/contents/.github/workflows/ci.yml?ref=" + sha)["sha"]

    require(workflow_sha(e["BASE_SHA"]) == workflow_sha(e["HEAD_SHA"]))
    pr, head, base = e["PR"], e["HEAD_SHA"], e["BASE_SHA"]
    reviews = get(f"/pulls/{pr}/reviews?per_page=100")
    require(isinstance(reviews, list) and len(reviews) < 100)
    receipt = hashlib.sha256(f"{pr}:{base}:{head}".encode()).hexdigest()
    last = ""
    for item in filter(ours, reviews):  # Oldest first.
        if item["commit_id"] == head and (item["body"] or "").startswith(f"<!-- approvabot:{receipt} -->"):
            return None
        mark = REVIEW_MARKER.match(item["body"] or "")
        if mark and mark.group(1) == pr and item["commit_id"] == mark.group(3):
            if mark.group(2, 3) == (base, head):
                return None
            last = mark.group(3)
    keys, spots = {}, {}
    try:
        comments = get(f"/pulls/{pr}/comments?per_page=100&sort=created&direction=desc")
        require(isinstance(comments, list))
        for item in filter(ours, comments):  # Newest first. GitHub clears line on outdated threads.
            mark = FINDING_MARKER.fullmatch((item["body"] or "").rsplit("\n", 1)[-1])
            if mark and type(item["id"]) is int and type(item.get("line")) is int:
                keys.setdefault(mark.group(1), item["id"])
                spots.setdefault((item["path"], item["side"], item["line"]), item["id"])
    except (ValueError, KeyError, TypeError, OSError, http.client.HTTPException):
        return History(last, {}, {}, False)
    return History(last, keys, spots, True)


def clean_verdict(result):
    return (result.verdict == "PASS" and result.reason_code == "APPROVED"
            and result.exact_head_verified and not result.rejected_findings_count
            and not result.blocking_count and all(f.severity == "info" for f in result.findings))


def ours(item):
    user = item.get("user") or {}
    return user.get("login") == "github-actions[bot]" or (
        user.get("login") == "approvabot[bot]" and user.get("id") == 370484930
    )


def review(e, stage=lambda label: None):
    """Return the publishable review, or None when this exact pair already has one."""
    from claude_review_gate.prompts import build_system_prompt, build_user_prompt
    from claude_review_gate.sanitize import redact_secrets
    from claude_review_gate.verdict import parse_and_validate_verdict
    from context import TAG, excerpt
    from present import Scope, place, render

    stage("revision and review history")
    number, head, base = target(e)
    earlier = history(e)
    if earlier is None:
        return None
    client = github(e, number, head, base)
    ctx = snapshot(client, e, number, head, base)
    stage("diff coverage and size")
    diff, _, _ = client.get_compare_diff(
        REPO, base, head, max_files=MAX_FILES, max_diff_bytes=MAX_PATCH_BYTES,
        expected_changed_files=ctx.changed_files, expected_additions=ctx.additions,
        expected_deletions=ctx.deletions,
    )
    require(diff and diff.coverage_verified)
    # A file name with control characters could forge a prompt section.
    require(not any(re.search(r"[\x00-\x1f\x7f]", f.filename + f.previous_filename) for f in diff.files))
    # The replacement has no underscore, so nested tags cannot recombine into a real one.
    prompt = re.sub(TAG, "neutralized-tag", build_user_prompt(ctx, diff), flags=re.IGNORECASE)

    def public(text):
        return redact_secrets(text) == text and "PRIVATE KEY-----" not in text

    def request(content):
        payload = {"model": MODEL, "max_tokens": OUTPUT_LIMIT, "service_tier": "standard_only",
                   "thinking": {"type": "between_tools"}, "system": build_system_prompt() + CONTRACT,
                   "messages": [{"role": "user", "content": content}]}
        return json.dumps(payload, separators=(",", ":")).encode()

    stage("prompt safety and request size")
    require(public(prompt))
    body, context_files = request(prompt), 0
    require(len(body) <= MAX_REQUEST_BYTES)
    if re.fullmatch(r"[0-9a-f]{40}", client.merge_base):
        extra, count = excerpt(diff, base_reader(e, client.merge_base), MAX_REQUEST_BYTES - len(body))
        fuller = request(prompt + extra)
        if count and public(extra) and len(fuller) <= MAX_REQUEST_BYTES:
            body, context_files = fuller, count
    stage("identity exchange")
    token = exchange(e)
    stage("revision freshness")
    require(snapshot(client, e, number, head, base) == ctx)
    stage("provider response")
    reply = call("api.anthropic.com", "POST", "/v1/messages",
                 {"Authorization": "Bearer " + token, "anthropic-version": "2026-10-21",
                  "Content-Type": "application/json"}, body)
    require(reply["type"] == "message" and reply["role"] == "assistant" and reply["model"] == MODEL)
    stage("complete model output")
    require(reply["stop_reason"] == "end_turn" and len(reply["content"]) == 1)
    block = reply["content"][0]
    require(block["type"] == "text")
    stage("model JSON and revision binding")
    obj = json.loads(block["text"], object_pairs_hook=unique)
    require(obj["reviewed_head_sha"] == head and obj["reviewed_base_sha"] == base)
    # Keep strict evidence validation for any potentially approving review.
    stage("verdict schema and usage")
    result = parse_and_validate_verdict(
        block["text"], expected_head_sha=head, expected_base_sha=base, repository=REPO,
        pr_number=number, provider="anthropic", model=MODEL, diff_bundle=diff,
    )
    require(result.exact_head_verified and not result.rejected_findings_count)
    require(result.reason_code in ("APPROVED", "BLOCKING_FINDINGS", "CHANGES_REQUESTED"))
    n, m = reply["usage"]["input_tokens"], reply["usage"]["output_tokens"]
    require(type(n) is int and type(m) is int and 0 < n <= 32000 and 0 < m <= OUTPUT_LIMIT)
    offers = {(f["file"].strip(), f["line"], f.get("side", "RIGHT").strip().upper(), f["title"].strip()):
              f["suggestion"] for f in obj["findings"] if "suggestion" in f}
    stage("finding verification")
    placement = place(result.findings, diff, offers)
    scope = Scope(REPO, number, head, base, CI_NAME, e["CI_RUN"], MODEL, n, m, context_files)
    stage("revision freshness")
    require(snapshot(client, e, number, head, base) == ctx)
    stage("review rendering")
    report = render(result, placement, diff, earlier, scope)
    return result, report, clean_verdict(result) and not placement.withheld and not report["comments"]


if __name__ == "__main__":
    # Only fixed stage names may enter the diagnostic, never exceptions or response data.
    phase = "trusted engine verification"

    def record_stage(label):
        global phase
        phase = label

    try:
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
        verify_engine(Path("engine/src/claude_review_gate"))
        checked = review(os.environ, record_stage)
        record_stage("report encoding")
        if checked is None:
            print("Already reviewed this exact pair.")
            sys.exit(0)
        _, checked, clean = checked
        if not clean and not checked["comments"] and not checked["body"]:
            print("No new publishable findings.")
            sys.exit(0)
        encoded = json.dumps(checked, separators=(",", ":")).encode()
        require(len(encoded) <= MAX_PAYLOAD_BYTES)
        Path(os.environ["GITHUB_STEP_SUMMARY"]).write_text(checked["fallback"], encoding="utf-8")
        # Encode the bounded review as data for the separate publisher.
        with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as stream:
            print("report=" + base64.b64encode(encoded).decode(), file=stream)
            print(f"clean={str(clean).lower()}", file=stream)
            for key in ("pr", "head", "base"):
                print(f"{key}={checked[key]}", file=stream)

    except Exception:
        sys.exit(f"No verified report. Failed during {phase}.")
