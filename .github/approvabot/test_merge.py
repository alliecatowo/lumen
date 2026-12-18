"""Check the isolated GitHub merge step with only in-memory API replies."""

from copy import deepcopy
import hashlib
from textwrap import dedent
import unittest
from unittest.mock import patch

from test_publish import BASE, HEAD, ENV, JOBS, MERGE, PR, RULES, RUN, WORKFLOW


class TestMerge(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("socket.socket", side_effect=AssertionError("No network")))
        script = {"__name__": "test"}
        exec(compile(dedent(MERGE), "<merge>", "exec"), script)
        script["api"] = self.api
        self.merge = script["merge"]
        self.env = dict(ENV, APPROVAL_ID="87", GITHUB_REPOSITORY_ID="1156831489")
        self.live = dict(deepcopy(PR), user={"id": 98134425}, mergeable=True, mergeable_state="clean")
        self.live["head"]["repo"]["id"] = self.live["base"]["repo"]["id"] = 1156831489
        receipt = hashlib.sha256(f"9:{BASE}:{HEAD}".encode()).hexdigest()
        self.reviews = [dict(id=87, user={"login": "github-actions[bot]"}, state="APPROVED",
                             commit_id=HEAD, body=f"<!-- approvabot:{receipt} -->\nNo blocking findings.")]
        self.files = [dict(filename="CONTRIBUTING.md", status="modified")]
        self.rules = deepcopy(RULES)
        self.jobs = deepcopy(JOBS)
        self.writes = []

    def api(self, path, data=None):
        if data is not None:
            self.writes.append((path, data))
            return {"merged": True, "sha": "c" * 40}
        return {
            "": dict(allow_auto_merge=True, allow_merge_commit=True, default_branch="main"),
            "/pulls/9/files?per_page=100": self.files,
            "/pulls/9/reviews?per_page=100": self.reviews,
            "/pulls/9": self.live,
            "/rules/branches/main": self.rules,
            "/branches/main": {"commit": {"sha": BASE}, "protected": True, "protection": {"enabled": False}},
            "/actions/runs/10": dict(RUN, head_repository=self.live["head"]["repo"]),
            "/actions/runs/10/jobs?per_page=100": {"jobs": self.jobs},
        }[path]

    def test_exact_sha_after_approval(self):
        self.merge(self.env)
        self.assertEqual(self.writes, [("/pulls/9/merge", {"sha": HEAD, "merge_method": "merge"})])

    def test_policy_stops(self):
        for target, key, value in (
            (self.jobs[0], "conclusion", "failure"), (self.reviews[0], "state", "DISMISSED"),
            (self.reviews[0], "id", 88), (self.reviews[0], "commit_id", BASE),
            (self.live["head"], "sha", BASE), (self.live["base"], "sha", HEAD),
            (self.live["user"], "id", 7), (self.live, "draft", True),
            (self.files[0], "filename", "docs/playground.md"), (self.files[0], "status", "renamed"),
        ):
            with self.subTest(key=key, value=value), patch.dict(target, {key: value}):
                self.merge(self.env)
                self.assertFalse(self.writes)
        self.reviews.append({"state": "CHANGES_REQUESTED"})
        self.merge(self.env)
        self.reviews.pop()
        self.rules.append({"type": "pull_request"})
        self.merge(self.env)
        self.assertFalse(self.writes)

    def test_only_merge_has_contents_write(self):
        other, merge = WORKFLOW.read_text().split("\n  merge:")
        self.assertNotIn("contents: write", other)
        self.assertNotIn("uses:", merge)
        self.assertNotIn("id-token:", merge)
        self.assertNotIn("${{", MERGE)
