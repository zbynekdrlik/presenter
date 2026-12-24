"""The deploy watch (#1038): redeploy a site that came back behind main, report the rest, never PP.

Run: python3 -m unittest discover -s scripts/ci -p 'test_deploy_watch.py' -v
"""

from __future__ import annotations

import http.server
import json
import socket
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from urllib.parse import urlparse

import yaml

sys.path.insert(0, str(Path(__file__).resolve().parent))
import deploy_watch as dw  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"
MAIN = "0.4.419"
SHA = "00f4486bccda5b373dbf7525e654088339408008"
SNV, PRBA = dw.SITES


def load(name: str) -> dict:
    return yaml.safe_load((WORKFLOWS / name).read_text(encoding="utf-8"))


class FakeGitHub:
    """The GitHub REST API (an external service): runs, jobs, dispatches, issues."""

    def __init__(self, runs=(), active=(), jobs=None, issues=None) -> None:
        self.runs = list(runs)
        self.active = list(active)
        self.jobs = jobs or {}
        self.issues = dict(issues or {})  # title -> {"number", "body", "open"}
        self.dispatches = 0
        self.comments: list[tuple[int, str]] = []
        self.closed: list[int] = []
        self.next_number = 900

    def deploy_runs(self, head_sha):
        return [run for run in self.runs if run.get("head_sha") == head_sha]

    def active_deploy_runs(self):
        return self.active

    def run_jobs(self, run_id):
        return self.jobs.get(run_id, [])

    def dispatch_deploy(self):
        # Like GitHub: the dispatch creates a run of main's commit, started by the bot.
        self.dispatches += 1
        created = f"2026-12-05T{self.dispatches:02d}:00:00Z"
        self.runs.append(run(100 + self.dispatches, event="workflow_dispatch", status="in_progress", bot=True, created=created))

    def finish(self, run_id, snv, prba):
        next(r for r in self.runs if r["id"] == run_id)["status"] = "completed"
        self.jobs[run_id] = jobs(snv, prba)

    def find_issue(self, title):
        issue = self.issues.get(title)
        if issue and issue["open"]:
            return dw.Issue(issue["number"], issue["body"])
        return None

    def create_issue(self, title, body):
        self.next_number += 1
        self.issues[title] = {"number": self.next_number, "body": body, "open": True}

    def _by_number(self, number):
        return next(issue for issue in self.issues.values() if issue["number"] == number)

    def update_issue_body(self, number, body):
        self._by_number(number)["body"] = body

    def comment(self, number, body):
        self.comments.append((number, body))

    def close_issue(self, number):
        self._by_number(number)["open"] = False
        self.closed.append(number)


def run(run_id, *, event="push", status="completed", bot=False, created="2026-12-04T14:13:34Z"):
    login = dw.BOT_LOGIN if bot else "zbynekdrlik"
    return {
        "id": run_id,
        "head_sha": SHA,
        "event": event,
        "status": status,
        "created_at": created,
        "actor": {"login": login},
        "triggering_actor": {"login": login},
        "html_url": f"https://github.com/o/r/actions/runs/{run_id}",
    }


def jobs(snv="failure", prba="success"):
    return [
        {"name": "Build Release", "conclusion": "success"},
        {"name": SNV.deploy_job, "conclusion": snv},
        {"name": PRBA.deploy_job, "conclusion": prba},
    ]


def probes(**by_site):
    urls = {SNV.healthz_url: "SNV", PRBA.healthz_url: "PRBA"}

    def probe_site(url):
        value = by_site[urls[url]]
        return dw.Probe(None, "URLError: timed out") if value is None else dw.Probe(value)

    return probe_site


def title(site):
    return dw.REPORT_TITLE.format(site=site.name)


class SitesTest(unittest.TestCase):
    def test_sites_are_exactly_the_sites_deploy_yml_deploys(self):
        deploy = load("deploy.yml")["jobs"]
        inner = load("deploy-site.yml")["jobs"]
        (inner_job,) = inner.values()
        expected = []
        for key in ("deploy", "deploy-prba"):
            job = deploy[key]
            self.assertEqual(job["uses"], "./.github/workflows/deploy-site.yml")
            site = job["with"]["site"]
            url = f"http://{job['with']['deploy_host']}:{job['with']['http_port']}/healthz"
            name = f"{job['name']} / {inner_job['name'].replace('${{ inputs.site }}', site)}"
            expected.append(dw.Site(site, url, name))
        self.assertEqual(list(dw.SITES), expected)

    def test_a_switched_off_site_is_neither_deployed_nor_watched(self):
        """#1103: the same variable stops PRBA's deploy job and its watch."""
        cond = load("deploy.yml")["jobs"]["deploy-prba"]["if"]
        self.assertIn("&& vars.PRBA_DEPLOY == 'true'", cond)
        self.assertNotIn("vars.", str(load("deploy.yml")["jobs"]["deploy"].get("if", "")))
        (step,) = [s for s in load("deploy-watch.yml")["jobs"]["watch"]["steps"] if "deploy_watch.py" in s.get("run", "")]
        self.assertEqual(step["env"]["PRBA_DEPLOY"], "${{ vars.PRBA_DEPLOY }}")
        for env in ({}, {"PRBA_DEPLOY": ""}, {"PRBA_DEPLOY": "false"}):
            self.assertEqual(dw.sites_on(env), (SNV,))
        self.assertEqual(dw.sites_on({"PRBA_DEPLOY": "true"}), dw.SITES)

    def test_a_switched_off_site_gets_no_report(self):
        for env, reported in (({}, set()), ({"PRBA_DEPLOY": "true"}, {title(PRBA)})):
            gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("success", "skipped")})
            dw.run_watch(gh, MAIN, SHA, probes(SNV=MAIN, PRBA=None), sites=dw.sites_on(env))
            self.assertEqual(set(gh.issues), reported)
            self.assertEqual(gh.dispatches, 0)

    def test_pp_is_never_a_site(self):
        pp = load("release.yml")["jobs"]["deploy-pp"]["with"]
        for site in dw.SITES:
            self.assertNotEqual(site.name, pp["site"])
            self.assertNotEqual(urlparse(site.healthz_url).hostname, pp["deploy_host"])

    def test_the_only_deploy_it_starts_is_deploy_yml_on_main(self):
        self.assertEqual((dw.DEPLOY_WORKFLOW, dw.DEPLOY_REF), ("deploy.yml", "main"))
        on = load("deploy.yml")[True]  # yaml reads `on:` as True
        self.assertIn("workflow_dispatch", on)


class WorkflowTest(unittest.TestCase):
    def test_watch_workflow_runs_on_the_lan_runner_from_main(self):
        wf = load("deploy-watch.yml")
        on = wf[True]
        self.assertIn("schedule", on)
        self.assertEqual(on["workflow_run"]["workflows"], ["Deploy"])
        self.assertEqual(on["workflow_run"]["branches"], ["main"])
        self.assertEqual(wf["permissions"], {"actions": "write", "issues": "write", "contents": "read"})
        (job,) = wf["jobs"].values()
        self.assertEqual(job["runs-on"], "self-hosted")
        self.assertEqual(job["steps"][0]["with"]["ref"], "main")
        text = (WORKFLOWS / "deploy-watch.yml").read_text(encoding="utf-8")
        self.assertNotIn("continue-on-error", text)
        self.assertNotIn("secrets.", text)
        self.assertIn("scripts/ci/deploy_watch.py", job["steps"][-1]["run"])


class DecideTest(unittest.TestCase):
    def test_current_closes(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(MAIN), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.close, verdict.dispatch, verdict.report), ("current", True, False, False))

    def test_behind_dispatches_and_reports(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe("0.4.414"), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("behind", True, True))
        self.assertIn("attempt 1", verdict.key)

    def test_behind_compares_numbers_not_text(self):
        verdict = dw.decide(SNV, "0.4.100", dw.Probe("0.4.99"), dw.Runs(False, 0))
        self.assertEqual(verdict.state, "behind")

    def test_the_step_to_a_new_first_number_is_behind_not_ahead(self):
        # #1121: 0.4.461 -> 1.0.0; 461 is a bigger number, not a newer version.
        verdict = dw.decide(SNV, "1.0.0", dw.Probe("0.4.461"), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.dispatch), ("behind", True))

    def test_behind_while_a_deploy_runs_waits(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe("0.4.414"), dw.Runs(True, 0))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("deploying", False, False))

    def test_behind_after_the_retry_limit_reports_without_dispatch(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe("0.4.414"), dw.Runs(False, dw.MAX_BOT_DISPATCHES))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("retry-limit", False, True))

    def test_ahead_is_never_redeployed(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe("0.5.0"), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("ahead", False, True))

    def test_unreadable_live_version_is_reported(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe("0.4.419-dev"), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("unknown-version", False, True))

    def test_offline_after_a_failed_deploy_is_reported_not_dispatched(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(None, "timed out"), dw.Runs(False, 0, {"SNV": "failure"}))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.report), ("offline-failed", False, True))

    def test_offline_with_no_finished_deploy_is_reported(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(None, "timed out"), dw.Runs(False, 0))
        self.assertEqual((verdict.state, verdict.report), ("offline-failed", True))

    def test_offline_while_a_deploy_runs_waits(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(None, "timed out"), dw.Runs(True, 0))
        self.assertEqual((verdict.state, verdict.report, verdict.dispatch), ("deploying", False, False))

    def test_offline_after_a_good_deploy_is_quiet_and_closes(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(None, "timed out"), dw.Runs(False, 0, {"SNV": "success"}))
        self.assertEqual((verdict.state, verdict.report, verdict.close), ("offline-deployed", False, True))

    def test_same_version_after_a_failed_deploy_of_main_is_redeployed(self):
        verdict = dw.decide(SNV, MAIN, dw.Probe(MAIN), dw.Runs(False, 0, {"SNV": "failure"}))
        self.assertEqual((verdict.state, verdict.dispatch, verdict.close), ("behind", True, False))

    def test_no_deploy_run_yet_for_main_waits_for_the_push_run(self):
        runs = dw.Runs(False, 0, has_run=False)
        self.assertEqual(dw.decide(SNV, MAIN, dw.Probe("0.4.414"), runs).state, "deploying")
        self.assertEqual(dw.decide(SNV, MAIN, dw.Probe(None, "timed out"), runs).state, "deploying")

    def test_bad_main_version_is_an_error_of_the_watch(self):
        with self.assertRaises(dw.WatchError):
            dw.decide(SNV, "main", dw.Probe(MAIN), dw.Runs(False, 0))


class CollectRunsTest(unittest.TestCase):
    def test_counts_only_bot_dispatches_and_reads_the_latest_finished_run(self):
        gh = FakeGitHub(
            runs=[
                run(1, created="2026-12-04T14:00:00Z"),
                run(2, event="workflow_dispatch", bot=True, created="2026-12-05T10:00:00Z"),
                run(3, event="workflow_dispatch", created="2026-12-06T07:15:00Z"),
            ],
            jobs={1: jobs("failure"), 2: jobs("failure"), 3: jobs("success", "success")},
        )
        runs = dw.collect_runs(gh, SHA)
        self.assertEqual(runs.bot_dispatches, 1)
        self.assertFalse(runs.deploy_active)
        self.assertEqual(runs.site_jobs, {"SNV": "success", "PRBA": "success"})
        self.assertTrue(runs.latest_run_url.endswith("/3"))

    def test_a_rerun_of_an_older_run_counts_by_its_start(self):
        rerun = run(1, created="2026-12-04T14:00:00Z")
        rerun["run_started_at"] = "2026-12-06T07:00:00Z"  # "Re-run failed jobs" keeps created_at
        gh = FakeGitHub(
            runs=[rerun, run(2, event="workflow_dispatch", bot=True, created="2026-12-05T10:00:00Z")],
            jobs={1: jobs("success", "success"), 2: jobs("failure", "success")},
        )
        self.assertEqual(dw.collect_runs(gh, SHA).site_jobs["SNV"], "success")

    def test_a_persons_rerun_of_a_bot_dispatch_still_counts_as_the_bots(self):
        rerun = run(2, event="workflow_dispatch", bot=True)
        rerun["triggering_actor"] = {"login": "zbynekdrlik"}
        gh = FakeGitHub(runs=[run(1), rerun], jobs={2: jobs()})
        self.assertEqual(dw.collect_runs(gh, SHA).bot_dispatches, 1)

    def test_a_missing_push_run_is_waited_for_only_30_minutes(self):
        gh = FakeGitHub()
        self.assertFalse(dw.collect_runs(gh, SHA, commit_age_seconds=60).has_run)
        self.assertTrue(dw.collect_runs(gh, SHA, commit_age_seconds=dw.PUSH_RUN_GRACE_SECONDS + 1).has_run)
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN), commit_age_seconds=3600)
        self.assertEqual(gh.dispatches, 1)

    def test_a_queued_run_of_any_commit_counts_as_active(self):
        gh = FakeGitHub(runs=[run(1)], active=[{"status": "queued", "head_sha": "x"}], jobs={1: jobs()})
        self.assertTrue(dw.collect_runs(gh, SHA).deploy_active)


class RunWatchTest(unittest.TestCase):
    def test_both_sites_behind_dispatch_once_and_open_one_issue_each(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "failure")})
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA="0.4.414"))
        self.assertEqual(gh.dispatches, 1)
        self.assertEqual({t for t, i in gh.issues.items() if i["open"]}, {title(SNV), title(PRBA)})

    def test_the_2026_12_04_incident_is_reported_then_redeployed_then_closed(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "success")})
        # The rig is packed: reported, nothing dispatched.
        dw.run_watch(gh, MAIN, SHA, probes(SNV=None, PRBA=MAIN))
        self.assertEqual(gh.dispatches, 0)
        self.assertIn(title(SNV), gh.issues)
        self.assertNotIn(title(PRBA), gh.issues)
        # Same state on the next tick: no new comment.
        dw.run_watch(gh, MAIN, SHA, probes(SNV=None, PRBA=MAIN))
        self.assertEqual(gh.comments, [])
        # The rig answers again with the old build: redeployed, the issue says so.
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))
        self.assertEqual(gh.dispatches, 1)
        self.assertEqual(len(gh.comments), 1)
        self.assertIn("dispatched", gh.comments[0][1])
        # The dispatched run is running: no second dispatch.
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))
        self.assertEqual(gh.dispatches, 1)
        # It landed: the issue is closed.
        gh.finish(101, "success", "success")
        dw.run_watch(gh, MAIN, SHA, probes(SNV=MAIN, PRBA=MAIN))
        self.assertFalse(gh.issues[title(SNV)]["open"])
        self.assertEqual(len(gh.closed), 1)

    def test_a_behind_site_is_not_dispatched_while_the_other_runs_a_newer_version(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "success")})
        verdicts = dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA="0.5.0"))
        self.assertEqual([v.state for v in verdicts], ["behind-held", "ahead"])
        self.assertEqual(gh.dispatches, 0)
        self.assertIn("NOT redeployed", gh.issues[title(SNV)]["body"])

    def test_only_a_behind_site_dispatches(self):
        for snv, prba in (("0.5.0", MAIN), (None, MAIN), ("x y", MAIN)):
            gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "success")})
            dw.run_watch(gh, MAIN, SHA, probes(SNV=snv, PRBA=prba))
            self.assertEqual(gh.dispatches, 0, snv)
        gh = FakeGitHub(runs=[run(1), *[run(i, event="workflow_dispatch", bot=True) for i in (2, 3, 4)]],
                        jobs={4: jobs("failure", "success")})
        verdicts = dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))
        self.assertEqual((verdicts[0].state, gh.dispatches), ("retry-limit", 0))

    def test_a_new_attempt_adds_exactly_one_comment(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "success")})
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))
        self.assertEqual(gh.comments, [])
        gh.finish(101, "failure", "success")  # the host dropped again during the deploy
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=MAIN))  # attempt 2 is running
        self.assertEqual(len(gh.comments), 1)
        self.assertIn("attempt 2", gh.comments[0][1])
        self.assertEqual(gh.dispatches, 2)

    def test_an_offline_deployed_site_keeps_an_ahead_report_open(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("success", "success")})
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.5.0", PRBA=MAIN))
        dw.run_watch(gh, MAIN, SHA, probes(SNV=None, PRBA=MAIN))
        self.assertTrue(gh.issues[title(SNV)]["open"])

    def test_an_offline_deployed_site_closes_a_held_report(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("failure", "success")})
        dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA="0.5.0"))
        self.assertIn("behind-held", gh.issues[title(SNV)]["body"])
        gh.finish(1, "success", "success")
        dw.run_watch(gh, MAIN, SHA, probes(SNV=None, PRBA="0.5.0"))
        self.assertFalse(gh.issues[title(SNV)]["open"])

    def test_an_unsafe_healthz_version_never_reaches_the_report(self):
        body = json.dumps({"version": "1.0.0\n::error::x @someone -->"}).encode()
        with HealthzServer(200, body) as server:
            seen = dw.probe(server.url, timeout=5)
        verdict = dw.decide(SNV, MAIN, seen, dw.Runs(False, 0))
        self.assertEqual(verdict.state, "unknown-version")
        for bad in ("\n", "::", "@", "-->"):
            self.assertNotIn(bad, verdict.message + verdict.key)

    def test_all_current_changes_nothing(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs("success", "success")})
        dw.run_watch(gh, MAIN, SHA, probes(SNV=MAIN, PRBA=MAIN))
        self.assertEqual((gh.dispatches, gh.issues, gh.comments), (0, {}, []))

    def test_dry_run_writes_nothing(self):
        gh = FakeGitHub(runs=[run(1)], jobs={1: jobs()})
        verdicts = dw.run_watch(gh, MAIN, SHA, probes(SNV="0.4.414", PRBA=None), dry_run=True)
        self.assertEqual([v.state for v in verdicts], ["behind", "offline-deployed"])
        self.assertEqual((gh.dispatches, gh.issues), (0, {}))


class HealthzServer:
    def __init__(self, status: int, body: bytes) -> None:
        reply = (status, body)

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802
                self.send_response(reply[0])
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(reply[1])

            def log_message(self, *args):
                pass

        self.server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}/healthz"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()


class ProbeTest(unittest.TestCase):
    def test_reads_the_version(self):
        body = json.dumps({"status": "ok", "version": "0.4.421", "channel": "release"}).encode()
        with HealthzServer(200, body) as server:
            self.assertEqual(dw.probe(server.url, timeout=5), dw.Probe("0.4.421"))

    def test_http_error_is_no_version(self):
        with HealthzServer(502, b"bad gateway") as server:
            self.assertEqual(dw.probe(server.url, timeout=5), dw.Probe(None, "HTTP 502"))

    def test_garbage_is_no_version(self):
        with HealthzServer(200, b"<html>") as server:
            self.assertIsNone(dw.probe(server.url, timeout=5).version)
        with HealthzServer(200, b'{"status":"ok"}') as server:
            self.assertEqual(dw.probe(server.url, timeout=5), dw.Probe(None, "no version in /healthz"))

    def test_closed_port_is_no_version(self):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        seen = dw.probe(f"http://127.0.0.1:{port}/healthz", timeout=5)
        self.assertIsNone(seen.version)
        self.assertTrue(seen.error)


class GitHubRestTest(unittest.TestCase):
    """The request shapes, against a local stand-in of the API."""

    def test_dispatch_posts_deploy_yml_on_main(self):
        seen = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):  # noqa: N802
                length = int(self.headers["Content-Length"])
                seen.append((self.path, json.loads(self.rfile.read(length)), self.headers["Authorization"]))
                self.send_response(204)
                self.end_headers()

            def log_message(self, *args):
                pass

        server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            gh = dw.GitHubRest(f"http://127.0.0.1:{server.server_port}", "o/r", "tok")
            gh.dispatch_deploy()
        finally:
            server.shutdown()
            server.server_close()
        self.assertEqual(seen, [("/repos/o/r/actions/workflows/deploy.yml/dispatches", {"ref": "main"}, "Bearer tok")])

    def test_issue_and_run_request_shapes(self):
        seen = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def _reply(self, payload):
                body = json.dumps(payload).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):  # noqa: N802
                seen.append(("GET", self.path, None))
                if "/issues" in self.path:
                    self._reply([
                        {"number": 5, "title": "x", "body": "", "pull_request": {}},
                        {"number": 7, "title": dw.REPORT_TITLE.format(site="SNV"), "body": "b"},
                    ])
                else:
                    self._reply({"workflow_runs": [{"id": 1}], "jobs": [{"name": "j"}]})

            def do_PATCH(self):  # noqa: N802
                length = int(self.headers["Content-Length"])
                seen.append(("PATCH", self.path, json.loads(self.rfile.read(length))))
                self._reply({})

            def log_message(self, *args):
                pass

        server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            gh = dw.GitHubRest(f"http://127.0.0.1:{server.server_port}", "o/r", "tok")
            self.assertEqual(gh.find_issue(dw.REPORT_TITLE.format(site="SNV")), dw.Issue(7, "b"))
            self.assertEqual(gh.deploy_runs(SHA), [{"id": 1}])
            self.assertEqual(gh.run_jobs(1), [{"name": "j"}])
            gh.close_issue(7)
        finally:
            server.shutdown()
            server.server_close()
        self.assertEqual(seen, [
            ("GET", "/repos/o/r/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100", None),
            ("GET", f"/repos/o/r/actions/workflows/deploy.yml/runs?head_sha={SHA}&per_page=100", None),
            ("GET", "/repos/o/r/actions/runs/1/jobs?per_page=100", None),
            ("PATCH", "/repos/o/r/issues/7", {"state": "closed", "state_reason": "completed"}),
        ])

    def test_api_error_is_an_error_of_the_watch(self):
        with HealthzServer(403, b'{"message":"Resource not accessible"}') as server:
            gh = dw.GitHubRest(server.url.removesuffix("/healthz"), "o/r", "tok")
            with self.assertRaises(dw.WatchError):
                gh.active_deploy_runs()


class ReadMainVersionTest(unittest.TestCase):
    def test_reads_the_repository_version(self):
        self.assertIsNotNone(dw.parse_version(dw.read_main_version(ROOT / "Cargo.toml")))

    def test_missing_version_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Cargo.toml"
            path.write_text("[workspace]\nmembers = []\n", encoding="utf-8")
            with self.assertRaises(dw.WatchError):
                dw.read_main_version(path)


if __name__ == "__main__":
    unittest.main()
