"""Offline publisher checks. The inline script is tested with every GitHub call replaced."""

import base64
import json
from copy import deepcopy
from pathlib import Path
from textwrap import dedent
import unittest
from unittest.mock import patch

from test_review import BASE, ENV, HEAD, JOBS, PR, RULES, RUN

WORKFLOW = Path(__file__).resolve().parents[1] / "workflows/approvabot-pr.yml"
_, PUBLISH, MERGE = WORKFLOW.read_text().split("        run: |\n")
SCRIPT = dedent(PUBLISH.split("\n  merge:")[0])


class TestPublisher(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("socket.socket", side_effect=AssertionError("No network")))
        self.script = {"__name__": "test"}
        exec(compile(SCRIPT, "<publisher>", "exec"), self.script)
        self.transport = self.script["api"]
        self.script["api"] = self.api
        self.reviews = []
        self.jobs = deepcopy(JOBS)
        self.live = dict(deepcopy(PR), mergeable=True, mergeable_state="clean")
        self.rules = deepcopy(RULES)
        self.report = dict(v=1, pr=9, head=HEAD, base=BASE, comments=[],
                           body="", fallback="")
        self.env = dict(ENV, CLEAN="true", REPORT=self.encode())

    def encode(self):
        return base64.b64encode(json.dumps(self.report).encode()).decode()

    def test_inline_never_approves_and_fallback_rechecks_head(self):
        self.report["fallback"] = "Check bounds."
        self.report["comments"] = [dict(id="0123456789abcdef", path="test.py", line=1,
                                        side="RIGHT", body="Check bounds.")]
        env = dict(self.env, REPORT=self.encode())
        self.assertRaises(ValueError, self.script["publish"], env)
        env["CLEAN"] = "false"
        self.script["publish"](env)
        self.assertEqual(self.reviews[0]["event"], "COMMENT")
        self.assertEqual(set(self.reviews[0]["comments"][0]), {"line", "path", "side", "body"})
        self.reviews.clear()

        def reject(path, data=None):
            if data and data.get("comments"):
                self.live["head"]["sha"] = "f" * 40
                raise self.script["Unattachable"]()
            return self.api(path, data)

        self.script["api"] = reject
        self.assertRaises(ValueError, self.script["publish"], env)
        self.assertEqual(self.reviews, [])

    def api(self, path, data=None):
        if data is not None:
            self.assertEqual(path, "/pulls/9/reviews")
            self.assertEqual(data["commit_id"], HEAD)
            self.assertNotIn(HEAD, data["body"])
            review = dict(data, id=87, user={"login": "approvabot[bot]", "id": 370484930}, state=data["event"] + "D")
            if data["event"] == "COMMENT":
                review["state"] = "COMMENTED"
            self.reviews.append(review)
            return review
        return {
            "/pulls/9/reviews?per_page=100": self.reviews,
            "/pulls/9": self.live,
            "/rules/branches/main": self.rules,
            "/branches/main": {"commit": {"sha": BASE}, "protected": True, "protection": {"enabled": False}},
            "/actions/runs/10": RUN,
            "/actions/runs/10/jobs?per_page=100": {"jobs": self.jobs},
        }[path]

    def test_identity_and_token_boundaries(self):
        author = self.script["app_author"]
        self.assertTrue(author({"user": {"login": "approvabot[bot]", "id": 370484930}}))
        for login, uid in (("github-actions[bot]", 370484930), ("approvabot[bot]", 1)):
            self.assertFalse(author({"user": {"login": login, "id": uid}}))
        with patch.dict("os.environ", READ_TOKEN="read", PUBLISH_TOKEN="write"), patch("http.client.HTTPSConnection") as conn:
            response = conn.return_value.getresponse.return_value
            response.status = 200
            response.getheader.return_value = None
            response.read.return_value = b'{}'
            for data, token in ((None, "read"), ({"event": "COMMENT"}, "write")):
                self.transport("/pulls/9/reviews", data)
                self.assertEqual(conn.return_value.request.call_args.kwargs["headers"]["Authorization"], "Bearer " + token)

    def test_legacy_actions_review_deduplicates(self):
        self.script["publish"](self.env)
        self.reviews[0]["user"] = {"login": "github-actions[bot]"}
        self.script["publish"](self.env)
        self.assertEqual(len(self.reviews), 1)

    def test_create_review_http_200(self):
        with patch.dict("os.environ", PUBLISH_TOKEN="offline"), patch("http.client.HTTPSConnection") as conn:
            response = conn.return_value.getresponse.return_value
            response.status = 200
            response.getheader.return_value = None
            response.read.return_value = b'{"state":"APPROVED"}'
            self.assertEqual(self.transport("/pulls/9/reviews", {"event": "APPROVE"})["state"], "APPROVED")
            response.status = 403
            self.assertRaises(ValueError, self.transport, "/pulls/9/reviews", {"event": "APPROVE"})

    def test_exact_clean_and_idempotent(self):
        self.assertEqual(self.script["publish"](self.env), 87)
        self.assertTrue(self.reviews[0]["body"].endswith("No blocking findings."))
        self.script["publish"](self.env)
        self.assertEqual([r["event"] for r in self.reviews], ["APPROVE"])

    def test_no_publication_when_stale(self):
        for key, value in (("GITHUB_EVENT_NAME", "other"), ("HEAD_SHA", "f" * 40),
                           ("GITHUB_RUN_ATTEMPT", "2"), ("REPORT", "")):
            self.assertRaises(ValueError, self.script["publish"], dict(self.env, **{key: value}))
        self.live["head"]["sha"] = "d" * 40
        self.assertRaises(ValueError, self.script["publish"], self.env)
        self.assertFalse(self.reviews)

    def test_comment_only(self):
        for key, value in (("CLEAN", "false"),):
            self.reviews.clear()
            self.script["publish"](dict(self.env, **{key: value}))
            self.assertEqual(self.reviews, [])

    def test_never_approve_draft(self):
        self.live["draft"] = True
        self.script["publish"](self.env)
        self.assertEqual(self.reviews, [])

    def test_required_human_rule(self):
        self.rules.append({"type": "pull_request"})
        self.script["publish"](self.env)
        self.assertEqual(self.reviews, [])

    def test_missing_stale_failed_and_pending_ci(self):
        for override in ({"name": "other"}, {"head_sha": BASE}, {"conclusion": "failure"},
                         {"conclusion": None}, {"run_attempt": 2}):
            self.reviews.clear()
            self.jobs[0] = dict(dict(name=JOBS[0]["name"], head_sha=HEAD, conclusion="success", run_attempt=1), **override)
            self.script["publish"](self.env)
            self.assertEqual(self.reviews, [])


if __name__ == "__main__":
    unittest.main()
