#!/usr/bin/env python3
"""Deploy watch (#1038): every site deploy.yml deploys runs main's version, or someone is told.

Usage: deploy_watch.py --cargo-toml Cargo.toml --main-sha <sha> --commit-time <unix> [--dry-run]

Run by deploy-watch.yml on the self-hosted runner (the one machine that reaches SNV
on the LAN and PRBA over tailscale): every 15 min, after every Deploy run on main,
and by hand. On 2026-12-04 SNV's deploy failed because the rig was packed (no answer
to ssh-keyscan); nothing retried it and nothing reported it, SNV ran v0.4.414 at a
service two days later.

For each site of SITES (exactly deploy.yml's sites, never PP: PP is deployed only by
a GitHub Release the owner asks for) the running version is read from /healthz and
compared with main's [workspace.package].version:

  current   the site runs main's version: its report issue (if any) is closed
  behind    the site answers with an older version (or with main's version while the
            last deploy of main's commit failed for it): deploy.yml is dispatched on
            main (unless a Deploy run is queued / running or not created yet, or the
            watch already dispatched MAX_BOT_DISPATCHES runs for this main commit).
            deploy.yml redeploys EVERY site, so the dispatch is held (and reported)
            while another site is `ahead` / `unknown-version`.
  ahead     the site runs a NEWER version: reported, never redeployed (that would
            overwrite newer bytes with older ones)
  offline   no answer: reported only when the last finished Deploy run of main's
            commit did not deploy the site; the next tick that gets an answer
            sees `behind` and redeploys

The report is ONE open issue per site (title REPORT_TITLE), commented only when the
state changes (the state key sits in a hidden marker of the body), closed once the
site runs main's version. A site that is behind or offline is not a failure of the
watch (exit 0); an error of the watch itself (GitHub API, unreadable Cargo.toml) is
(exit 1).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
import tomllib
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from collections.abc import Mapping
from typing import Protocol


@dataclass(frozen=True)
class Site:
    name: str
    healthz_url: str
    # The site's deploy job as the GitHub API names it: "<caller job> / <deploy-site.yml job>".
    deploy_job: str


# Pinned against deploy.yml's `deploy` and `deploy-prba` jobs by test_deploy_watch.py.
SITES = (
    Site("SNV", "http://presenter-snv.lan:80/healthz", "Deploy to Production / Deploy SNV"),
    Site("PRBA", "http://100.104.8.125:8081/healthz", "Deploy PRBA / Deploy PRBA"),
)

# #1103: a site here is deployed (its job's `if:` in deploy.yml) and watched only while this
# repository variable is "true". SNV has no switch.
SWITCHES = {"PRBA": "PRBA_DEPLOY"}

DEPLOY_WORKFLOW = "deploy.yml"
DEPLOY_REF = "main"
MAX_BOT_DISPATCHES = 3
BOT_LOGIN = "github-actions[bot]"
HEALTHZ_SECONDS = 10
# How long a main commit may go without its push Deploy run before the watch stops waiting
# for it (a dropped push event, `[skip ci]` in the merge title).
PUSH_RUN_GRACE_SECONDS = 30 * 60
REPORT_TITLE = "Deploy watch: {site} is not on main's version"
ACTIVE_STATUSES = frozenset({"queued", "in_progress", "waiting", "requested", "pending"})
STATE_MARKER = re.compile(r"<!-- deploy-watch-state: (.*?) -->")
VERSION = re.compile(r"^(\d+)\.(\d+)\.(\d+)$")
SAFE_TEXT = re.compile(r"[0-9A-Za-z.+_-]{1,40}")


class WatchError(Exception):
    """The watch itself cannot do its job (GitHub API, Cargo.toml)."""


def parse_version(text: str | None) -> tuple[int, int, int] | None:
    match = VERSION.match(text or "")
    if match is None:
        return None
    return (int(match[1]), int(match[2]), int(match[3]))


def read_main_version(cargo_toml: Path) -> str:
    try:
        data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
        version = data["workspace"]["package"]["version"]
    except (OSError, tomllib.TOMLDecodeError, KeyError, TypeError) as err:
        raise WatchError(f"cannot read [workspace.package].version from {cargo_toml}: {err}") from err
    if parse_version(version) is None:
        raise WatchError(f"main's version {version!r} is not X.Y.Z")
    return version


@dataclass(frozen=True)
class Probe:
    version: str | None
    error: str | None = None


def probe(url: str, timeout: float = HEALTHZ_SECONDS) -> Probe:
    """The site's running version from /healthz, or why there is none."""
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            payload = json.loads(response.read(1_000_000))
    except urllib.error.HTTPError as err:
        return Probe(None, f"HTTP {err.code}")
    except (urllib.error.URLError, OSError, ValueError) as err:
        return Probe(None, _safe(f"{type(err).__name__}: {err}", 120))
    version = payload.get("version") if isinstance(payload, dict) else None
    if not isinstance(version, str):
        return Probe(None, "no version in /healthz")
    # The text goes into a workflow command and an issue body: never a newline, `::`, `@` or `-->`.
    return Probe(version if SAFE_TEXT.fullmatch(version) else "(unreadable)")


def _safe(text: str, limit: int) -> str:
    return re.sub(r"[^0-9A-Za-z .,:/_()'-]", "?", text).replace("::", ": ").replace("--", "- ")[:limit]


@dataclass(frozen=True)
class Runs:
    """What deploy.yml did for main's commit."""

    deploy_active: bool
    bot_dispatches: int
    # Conclusion of the site's job in the latest FINISHED run of main's commit, per site
    # name; a site missing here had no such run (or no such job in it).
    site_jobs: dict[str, str] = field(default_factory=dict)
    latest_run_url: str | None = None
    # False right after a push to main, before GitHub created its Deploy run (that run
    # comes: never dispatch a duplicate then).
    has_run: bool = True


@dataclass(frozen=True)
class Verdict:
    state: str
    dispatch: bool = False
    report: bool = False
    close: bool = False
    # When set, `close` closes only a report whose stored state is one of these.
    close_states: tuple[str, ...] | None = None
    key: str = ""
    message: str = ""


# A site in one of these states must not be overwritten by a deploy.yml dispatch, which
# deploys EVERY site of deploy.yml (review of #1038: a rollback of the other site).
HOLDS_DISPATCH = frozenset({"ahead", "unknown-version"})


def decide(site: Site, main_version: str, seen: Probe, runs: Runs) -> Verdict:
    main = parse_version(main_version)
    if main is None:
        raise WatchError(f"main's version {main_version!r} is not X.Y.Z")
    if seen.version is None:
        return _decide_offline(site, main_version, seen, runs)
    live = parse_version(seen.version)
    if live is None:
        return Verdict(
            "unknown-version",
            report=True,
            key=f"unknown-version {seen.version} {main_version}",
            message=f"{site.name} answers with version {seen.version}, which is not X.Y.Z; main is v{main_version}.",
        )
    if live > main:
        return Verdict(
            "ahead",
            report=True,
            key=f"ahead {seen.version} {main_version}",
            message=(
                f"{site.name} runs v{seen.version}, NEWER than main's v{main_version}. Not redeployed: "
                "that would overwrite newer bytes with older ones. A person decides."
            ),
        )
    job = runs.site_jobs.get(site.name)
    if live == main and job in (None, "success"):
        return Verdict("current", close=True, message=f"{site.name} now runs v{main_version}, main's version.")
    if runs.deploy_active or not runs.has_run:
        return Verdict("deploying", message=f"{site.name} runs v{seen.version}; a Deploy run is on its way.")
    # Behind, or main's version string but the last deploy of main's commit failed for this
    # site (a commit that kept the version): either way main's bytes are not there.
    why = (
        f"runs v{seen.version}, main is v{main_version}"
        if live < main
        else (
            f"runs v{seen.version} = main's version, but its job in the last deploy of main's commit ended "
            f"`{job}` (perhaps a run started for another site)"
        )
    )
    if runs.bot_dispatches >= MAX_BOT_DISPATCHES:
        return Verdict(
            "retry-limit",
            report=True,
            key=f"retry-limit {seen.version} {main_version}",
            message=(
                f"{site.name} answers but {why}, and the watch already dispatched {runs.bot_dispatches} deploys "
                "of this commit. No more retries: the deploy itself fails, a person must look at the last run."
            ),
        )
    attempt = runs.bot_dispatches + 1
    return Verdict(
        "behind",
        dispatch=True,
        report=True,
        key=f"behind {seen.version} {main_version} attempt {attempt}",
        message=(
            f"{site.name} answers again but {why}: deploy.yml dispatched on main "
            f"(attempt {attempt}/{MAX_BOT_DISPATCHES}; it redeploys every deploy.yml site)."
        ),
    )


def hold_dispatch(verdict: Verdict, blockers: list[str]) -> Verdict:
    """A behind site whose dispatch would overwrite a site that runs a newer / unknown version."""
    return Verdict(
        "behind-held",
        report=True,
        key=verdict.key.replace("behind", "behind-held", 1),
        message=(
            verdict.message.split(": deploy.yml dispatched")[0]
            + f". NOT redeployed: deploy.yml also deploys {', '.join(blockers)}, which runs a newer or "
            "unknown version (a redeploy would roll it back). A person decides."
        ),
    )


def _decide_offline(site: Site, main_version: str, seen: Probe, runs: Runs) -> Verdict:
    job = runs.site_jobs.get(site.name)
    if job == "success":
        # Deployed main's commit, then switched off (a packed rig): nothing to redeploy. Only a
        # report about a failed / missing deploy is closed; `ahead` or `retry-limit` still stands.
        return Verdict(
            "offline-deployed",
            close=True,
            close_states=("offline-failed", "behind", "behind-held"),
            message=f"{site.name} does not answer now ({seen.error}), but its deploy of main's v{main_version} succeeded.",
        )
    if job is None and (runs.deploy_active or not runs.has_run):
        return Verdict("deploying", message=f"{site.name} does not answer ({seen.error}); a Deploy run is on its way.")
    result = f"its deploy job ended `{job}`" if job else "no finished Deploy run deployed it"
    return Verdict(
        "offline-failed",
        report=True,
        key=f"offline-failed {job} {main_version}",
        message=(
            f"{site.name} does not answer ({seen.error}) and {result} for main's v{main_version}. "
            "The watch redeploys it as soon as it answers again."
        ),
    )


@dataclass(frozen=True)
class Issue:
    number: int
    body: str


class GitHub(Protocol):
    def deploy_runs(self, head_sha: str) -> list[dict]: ...
    def active_deploy_runs(self) -> list[dict]: ...
    def run_jobs(self, run_id: int) -> list[dict]: ...
    def dispatch_deploy(self) -> None: ...
    def find_issue(self, title: str) -> Issue | None: ...
    def create_issue(self, title: str, body: str) -> None: ...
    def update_issue_body(self, number: int, body: str) -> None: ...
    def comment(self, number: int, body: str) -> None: ...
    def close_issue(self, number: int) -> None: ...


def collect_runs(gh: GitHub, main_sha: str, commit_age_seconds: float = 0) -> Runs:
    runs = gh.deploy_runs(main_sha)
    active = any(run.get("status") in ACTIVE_STATUSES for run in gh.active_deploy_runs())
    active = active or any(run.get("status") in ACTIVE_STATUSES for run in runs)
    bot = sum(
        1
        for run in runs
        if run.get("event") == "workflow_dispatch"
        # `actor` = who started the run first; a person's re-run changes only triggering_actor.
        and (run.get("actor") or {}).get("login") == BOT_LOGIN
    )
    finished = [run for run in runs if run.get("status") == "completed"]
    if not finished:
        return Runs(active, bot, has_run=bool(runs) or commit_age_seconds > PUSH_RUN_GRACE_SECONDS)
    # A re-run keeps its created_at: the latest START decides which result is current.
    latest = max(finished, key=lambda run: (run.get("run_started_at") or run.get("created_at") or "", run.get("id") or 0))
    jobs = {job.get("name"): job.get("conclusion") or "none" for job in gh.run_jobs(latest["id"])}
    site_jobs = {site.name: jobs[site.deploy_job] for site in SITES if site.deploy_job in jobs}
    return Runs(active, bot, site_jobs, latest.get("html_url"))


def render_body(site: Site, verdict: Verdict, runs: Runs) -> str:
    lines = [
        f"<!-- deploy-watch-state: {verdict.key} -->",
        f"**{site.name}** (`{site.healthz_url}`) is not on main's version.",
        "",
        verdict.message,
        "",
    ]
    if runs.latest_run_url:
        lines += [f"Last finished Deploy run of main's commit: {runs.latest_run_url}", ""]
    lines += [
        "Written by the deploy watch (`.github/workflows/deploy-watch.yml`, #1038), which checks every "
        "15 minutes and after every Deploy run. It closes this issue itself once the site runs main's version.",
    ]
    return "\n".join(lines)


def sync_report(gh: GitHub, site: Site, verdict: Verdict, runs: Runs) -> None:
    title = REPORT_TITLE.format(site=site.name)
    if not (verdict.report or verdict.close):
        return
    issue = gh.find_issue(title)
    if verdict.close:
        stored = STATE_MARKER.search(issue.body or "") if issue is not None else None
        stored_state = stored[1].split(" ")[0] if stored else None
        if issue is not None and (verdict.close_states is None or stored_state in verdict.close_states):
            gh.comment(issue.number, verdict.message + " Closing.")
            gh.close_issue(issue.number)
        return
    body = render_body(site, verdict, runs)
    if issue is None:
        gh.create_issue(title, body)
        return
    marker = STATE_MARKER.search(issue.body or "")
    if marker is None or marker[1] != verdict.key:
        gh.update_issue_body(issue.number, body)
        gh.comment(issue.number, verdict.message)


def sites_on(env: Mapping[str, str]) -> tuple[Site, ...]:
    """The sites that are not switched off."""
    return tuple(site for site in SITES if site.name not in SWITCHES or env.get(SWITCHES[site.name]) == "true")


def run_watch(
    gh: GitHub,
    main_version: str,
    main_sha: str,
    probe_site=probe,
    dry_run: bool = False,
    commit_age_seconds: float = 0,
    sites: tuple[Site, ...] = SITES,
) -> list[Verdict]:
    runs = collect_runs(gh, main_sha, commit_age_seconds)
    decided = []
    for site in sites:
        seen = probe_site(site.healthz_url)
        decided.append((site, seen, decide(site, main_version, seen, runs)))
    blockers = [site.name for site, _, verdict in decided if verdict.state in HOLDS_DISPATCH]
    verdicts = []
    for site, seen, verdict in decided:
        if verdict.dispatch and blockers:
            verdict = hold_dispatch(verdict, blockers)
        print(f"{site.name}: {verdict.state} (live {seen.version or seen.error}, main {main_version}) {verdict.message}")
        if verdict.report:
            print(f"::warning title=Deploy watch {site.name}::{verdict.message}")
        verdicts.append((site, verdict))
    if any(verdict.dispatch for _, verdict in verdicts):
        print(f"Dispatching {DEPLOY_WORKFLOW} on {DEPLOY_REF}{' (dry run: not sent)' if dry_run else ''}")
        if not dry_run:
            gh.dispatch_deploy()
    if not dry_run:
        for site, verdict in verdicts:
            sync_report(gh, site, verdict, runs)
    return [verdict for _, verdict in verdicts]


class GitHubRest:
    """The REST calls of the watch, with the job's GITHUB_TOKEN."""

    def __init__(self, api_url: str, repo: str, token: str) -> None:
        self.base = f"{api_url.rstrip('/')}/repos/{repo}"
        self.token = token

    def _call(self, method: str, path: str, payload: dict | None = None) -> object:
        data = None if payload is None else json.dumps(payload).encode()
        request = urllib.request.Request(f"{self.base}{path}", data=data, method=method)
        request.add_header("Authorization", f"Bearer {self.token}")
        request.add_header("Accept", "application/vnd.github+json")
        request.add_header("X-GitHub-Api-Version", "2022-11-28")
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                raw = response.read()
        except urllib.error.HTTPError as err:
            detail = err.read(2000).decode(errors="replace")
            raise WatchError(f"GitHub {method} {path}: HTTP {err.code} {detail}") from err
        except (urllib.error.URLError, OSError) as err:
            raise WatchError(f"GitHub {method} {path}: {err}") from err
        return json.loads(raw) if raw else None

    def deploy_runs(self, head_sha: str) -> list[dict]:
        found = self._call("GET", f"/actions/workflows/{DEPLOY_WORKFLOW}/runs?head_sha={head_sha}&per_page=100")
        return list(found["workflow_runs"])

    def active_deploy_runs(self) -> list[dict]:
        found = self._call("GET", f"/actions/workflows/{DEPLOY_WORKFLOW}/runs?per_page=20")
        return list(found["workflow_runs"])

    def run_jobs(self, run_id: int) -> list[dict]:
        return list(self._call("GET", f"/actions/runs/{run_id}/jobs?per_page=100")["jobs"])

    def dispatch_deploy(self) -> None:
        self._call("POST", f"/actions/workflows/{DEPLOY_WORKFLOW}/dispatches", {"ref": DEPLOY_REF})

    def find_issue(self, title: str) -> Issue | None:
        # One page: the bot opens at most one issue per site, plus the odd other bot issue.
        found = self._call("GET", "/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100")
        for item in found:
            if "pull_request" not in item and item.get("title") == title:
                return Issue(item["number"], item.get("body") or "")
        return None

    def create_issue(self, title: str, body: str) -> None:
        self._call("POST", "/issues", {"title": title, "body": body})

    def update_issue_body(self, number: int, body: str) -> None:
        self._call("PATCH", f"/issues/{number}", {"body": body})

    def comment(self, number: int, body: str) -> None:
        self._call("POST", f"/issues/{number}/comments", {"body": body})

    def close_issue(self, number: int) -> None:
        self._call("PATCH", f"/issues/{number}", {"state": "closed", "state_reason": "completed"})


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cargo-toml", type=Path, required=True)
    parser.add_argument("--main-sha", required=True)
    parser.add_argument("--commit-time", type=int, required=True, help="unix time of main's commit")
    parser.add_argument("--dry-run", action="store_true", help="decide and print, change nothing")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"[0-9a-f]{40}", args.main_sha):
        print(f"::error::--main-sha {args.main_sha!r} is not a full commit sha")
        return 1
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN") or ""
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    if not token or not repo:
        print("::error::GITHUB_TOKEN (or GH_TOKEN) and GITHUB_REPOSITORY must be set")
        return 1
    gh = GitHubRest(os.environ.get("GITHUB_API_URL", "https://api.github.com"), repo, token)
    try:
        main_version = read_main_version(args.cargo_toml)
        age = time.time() - args.commit_time
        sites = sites_on(os.environ)
        for site in SITES:
            if site not in sites:
                print(f"{site.name}: switched off ({SWITCHES[site.name]} is not 'true')")
        run_watch(gh, main_version, args.main_sha, dry_run=args.dry_run, commit_age_seconds=age, sites=sites)
    except WatchError as err:
        print(f"::error::deploy watch: {err}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
