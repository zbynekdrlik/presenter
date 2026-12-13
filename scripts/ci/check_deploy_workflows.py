#!/usr/bin/env python3
"""Guard deploy workflows against reaching the WRONG host over SSH (#795).

The self-hosted runner shares ONE ``~/.ssh/config`` across every job. A deploy
job's SSH setup step writes a ``Host deploy-target`` alias pointing at its own
``DEPLOY_HOST``. #795: release.yml wrote that alias only AFTER ``ssh-keyscan``
succeeded; when keyscan failed (PP offline) the step aborted before rewriting,
so the alias still held the PREVIOUS job's host (SNV prod), and the
``if: always()`` "Start service" step then ran ``ssh deploy-target`` against
SNV instead of PP.

Two invariants are enforced for every job whose step writes the
``Host deploy-target`` alias:

1. The setup step has an ``id`` and writes the alias (truncating ``>``, never
   appending ``>>``) BEFORE its first ``ssh-keyscan`` — so a keyscan failure can
   never leave a stale alias from another job behind.
2. Every later step that talks to ``deploy-target`` (ssh/scp/rsync) and would
   run after an earlier failure (its ``if:`` uses ``always()``, ``failure()`` or
   ``cancelled()``) is ALSO gated on
   ``steps.<setup-id>.outcome == 'success'`` — so a recovery step (#469) only
   touches a host the job actually set up.

A third invariant covers STAGED deploys (a job whose step swaps the new
binaries in with ``mv ... staging.new/...``, deploy.yml since 2026-07-18):
until that swap step, ``<deploy dir>/ingest_bibles`` and
``<deploy dir>/import_propresenter`` are still the PREVIOUS release's binaries.

3. No step before the swap runs a tool from the deploy dir itself (only the
   staged ``staging.new/`` copy) — the old tool imports with the old parser
   (#851 D1: PARSER_VERSION 2 never reached SNV, the old binary saw its own
   digest and skipped every translation).
4. ``ingest_bibles`` runs after the swap AND after a step that waits for
   ``/healthz`` (a ``/healthz`` request inside a ``for`` / ``until`` / ``while``
   loop). It opens the database with the migrations of its own build:
   before the swap, a deploy that then stops would leave a migrated database
   the old service refuses to boot on; right after the restart it would race
   the new service's own migration run.

6. A GitHub-hosted job never runs on ``ubuntu-latest`` (#964): the image
   rolled to Ubuntu 26.04 and the release binary needed glibc 2.43, which
   SNV / PP (Ubuntu 24.04) do not have. Pin ``ubuntu-24.04``.

5. A workflow a push to ``dev`` starts (``push`` / ``workflow_run`` whose
   branch filter reaches dev) never deploys the Companion module or reaches a
   production Companion host (no ``deploy_companion_module.sh``,
   ``repin-presenter-connection.py``, ``/opt/companion-module-dev``,
   ``companion-pp`` / ``companion-snv``, ``systemctl … companion``). Companion runs only on the
   production hosts, so a dev push restarted the operators' Companion on SNV
   and PP about 50 min later, whenever that landed (2026-10-14, a PP event at
   18:00), and put unreleased plugin code next to the released server. The
   module ships with the release: deploy.yml (SNV) and release.yml (PP).

7. A job that deploys the presenter service (``systemctl enable
   ${{ env.SERVICE_NAME }}``) has the step "Configure listening transcription"
   (#852 C3-8) BEFORE that start, and the step is EXACTLY the canonical one
   (``LISTEN_STEP_ENV`` + ``LISTEN_STEP_RUN`` below; only the etc dir differs
   per workflow): the ``LISTEN_SONIOX_API_KEY`` and (#999) the
   ``LISTEN_GEMINI_API_KEY`` secrets → ONE 0600 ``listen.env`` written under
   ``umask 077`` through ``printf`` piped into ssh stdin (a line pair per key
   that is set), the file REMOVED when both secrets are empty (the deploy goes
   on), a key never echoed or in an argv. A shape comparison, not a shell parser: any edit of
   the step (a ``tee``, a ``set -x``, a redirect, another write) fails until
   the canonical text here is changed with it, in review. The secret appears
   in no other step, no other job key and no workflow-level key (any
   spelling GitHub accepts, ``toJSON(secrets)`` too); the step has exactly
   ``name``/``env``/``run``, names ONE etc dir, and its job / workflow sets no
   ``defaults.run.shell`` and no shell-tracing env (``SHELLOPTS``, ``BASH_ENV``
   …). ``vars.LISTEN_SONIOX_MODEL`` / ``vars.LISTEN_GEMINI_MODEL`` are trusted (repository admins only). A service deploy job is
   recognised by ``systemctl enable ${{ env.SERVICE_NAME }}``: a job that
   starts the service another way is not checked, so deploy jobs keep the
   shared ``enable … && start`` shape.

8. The ``PRESENTER_ACME_DNS_TOKEN`` secret (#1011, the DNS token of the local
   HTTPS certificate) appears in ONE place: the step "Configure local HTTPS"
   of ``deploy-site.yml``, which must be there, before the service start, and
   EXACTLY the canonical one (``TLS_STEP_ENV`` + ``TLS_STEP_RUN``, only on a
   hardware site). Same shape comparison and the same reasons as 7: 0600
   ``tls.env`` under ``umask 077`` through ``printf`` into ssh stdin, replaced
   only by a complete new file, REMOVED without a ``tls_name``, a missing secret never fails the deploy,
   the token never echoed or in an argv. No other workflow (the dev deploy
   included), job key or workflow key may carry it.
9. No workflow step reinstalls, restarts or stops a Cloudflare tunnel itself
   (#1009): every deploy did, and on 2026-11-29 the stop hung for 90 s and cut
   the public hostname during the service. Only
   ``scripts/deploy/ensure_cloudflared.sh`` does it, and only when the token
   changed or the tunnel is not running. A step that carries a
   ``CLOUDFLARED_CREDS*`` secret is EXACTLY one of the approved ones
   (``TUNNEL_STEPS`` below: name, ``if``, ``env`` and ``run``, nothing else):
   the token and that script go into ``sudo bash -s`` over ssh stdin. As in
   invariant 7 this compares shapes on purpose: a token leaks in more ways
   than a pattern can list (``printenv``, ``declare -p``, a tracing shell).
   The secret is in no other step, job key or workflow key, and nothing
   around the step traces or replaces its shell.

10. The live check of the listening providers (#852 C7a) is a job of its own
   per site, never a step of a deploy job: a refused provider key must not
   skip another site's deploy or an HTTPS check, and re-running only that job
   must deploy nothing. Every job that calls ``deploy-site.yml`` has exactly
   one job that calls ``check-listen-providers.yml``: that one ``needs`` only
   the deploy job, has no condition, takes the same host, user and port and
   the site's own SSH key, and no job needs it. Both workflows are called in
   one spelling (``./.github/workflows/…``); GitHub's other spellings are
   recognised, checked the same and refused. No other workflow may name
   ``check_listen_providers`` (its unit tests aside) or the endpoint; a name
   hidden from this text search (a glob, a variable) is left to review. The
   workflow itself is compared as a whole, for the same reason as in
   invariant 7: its only keys are name, on and jobs, its one job has exactly
   the approved steps (``PROVIDER_STEPS`` below), and they use an alias, key
   and ``known_hosts`` of the job's own in ``RUNNER_TEMP``, never the runner's
   shared ``~/.ssh`` (#795). Change a step and its copy together, in review.

Usage: check_deploy_workflows.py [WORKFLOW.yml ...]
       (default: every .github/workflows/*.yml)
Exit 0 when clean, 1 on any violation (each printed as a GitHub ::error::).
"""

from __future__ import annotations

import fnmatch
import glob
import os
import re
import sys
from dataclasses import dataclass
from typing import Any

import yaml

ALIAS = "deploy-target"
ALIAS_HOST_RE = re.compile(r"^\s*Host\s+deploy-target\s*$", re.MULTILINE)
CONFIG_WRITE_RE = re.compile(r"cat\s+(>>?)\s*~/\.ssh/config")
KEYSCAN_RE = re.compile(r"\bssh-keyscan\b")
# A step "talks to deploy-target" when the alias appears anywhere on an
# executable line (`ssh deploy-target`, `ssh -o X \` + `deploy-target "..."`,
# scp/rsync `deploy-target:/path`). Deliberately broad: a false positive fails
# loudly and is trivially gated; a false negative is the #795 incident.
REMOTE_USE_RE = re.compile(r"\bdeploy-target\b")
STATUS_FN_RE = re.compile(r"\b(always|failure|cancelled)\s*\(\s*\)")
# A staged deploy swaps the new binaries in with `mv ... staging.new/<file>`.
SWAP_RE = re.compile(r"\bmv\b[^\n]*\bstaging\.new/")
TOOLS = ("ingest_bibles", "import_propresenter")
COMPANION_DEPLOY_RE = re.compile(
    r"deploy_companion_module\.sh|repin-presenter-connection\.py|/opt/companion-module-dev"
    r"|\bcompanion-pp\b|\bcompanion-snv\b"
    r"|systemctl\s+(?:-\S+\s+)*(?:stop|start|restart|reload|kill)\s+(?:-\S+\s+)*companion\b"
)
ENV_ASSIGN_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=")
# #852 C3-8: the service deploy start and the listening transcription key file.
SERVICE_DEPLOY_RE = re.compile(r"systemctl\s+enable\s+\$\{\{\s*env\.SERVICE_NAME\s*\}\}")
LISTEN_SECRET = "secrets.LISTEN_SONIOX_API_KEY` / `secrets.LISTEN_GEMINI_API_KEY"
LISTEN_STEP_NAME = "Configure listening transcription"
# GitHub reads secret names case-insensitively, by property or index, and
# `toJSON(secrets)` dumps them all.
LISTEN_SECRET_RE = re.compile(
    r"secrets\s*(?:\.\s*|\[\s*['\"])LISTEN_(?:SONIOX|GEMINI)_API_KEY\b|toJSON\s*\(\s*secrets\s*\)", re.IGNORECASE
)
# Env names that trace or replace the shell of a `run` step.
TRACE_ENV = {"SHELLOPTS", "BASHOPTS", "BASH_ENV", "ENV", "PS4"}
LISTEN_STEP_ENV = {
    "LISTEN_SONIOX_API_KEY": "${{ secrets.LISTEN_SONIOX_API_KEY }}",
    "LISTEN_SONIOX_MODEL": "${{ vars.LISTEN_SONIOX_MODEL }}",
    "LISTEN_GEMINI_API_KEY": "${{ secrets.LISTEN_GEMINI_API_KEY }}",
    "LISTEN_GEMINI_MODEL": "${{ vars.LISTEN_GEMINI_MODEL }}",
}
# The step's `run`, with `<ETC>` for the etc dir. Compared line by line after
# stripping indentation and blank lines (`_normalized_run`).
LISTEN_STEP_RUN = """
set -euo pipefail
SECRET_FILE=<ETC>/listen.env
if [ -n "$LISTEN_SONIOX_API_KEY" ] || [ -n "$LISTEN_GEMINI_API_KEY" ]; then
ssh deploy-target "sudo install -d -m 755 <ETC>"
{
[ -z "$LISTEN_SONIOX_API_KEY" ] || printf 'PRESENTER_LISTEN_SONIOX_API_KEY=%s\\nPRESENTER_LISTEN_SONIOX_MODEL=%s\\n' \\
"$LISTEN_SONIOX_API_KEY" "${LISTEN_SONIOX_MODEL:-stt-rt-v6}"
[ -z "$LISTEN_GEMINI_API_KEY" ] || printf 'PRESENTER_LISTEN_GEMINI_API_KEY=%s\\nPRESENTER_LISTEN_GEMINI_MODEL=%s\\n' \\
"$LISTEN_GEMINI_API_KEY" "${LISTEN_GEMINI_MODEL:-gemini-4-live-translate}"
} | ssh deploy-target "sudo sh -c 'umask 077 && cat > $SECRET_FILE'"
echo "Listening keys written to $SECRET_FILE (0600 root-only): soniox=${LISTEN_SONIOX_API_KEY:+set} model=${LISTEN_SONIOX_MODEL:-stt-rt-v6}, gemini=${LISTEN_GEMINI_API_KEY:+set} model=${LISTEN_GEMINI_MODEL:-gemini-4-live-translate}"
else
ssh deploy-target "sudo rm -f $SECRET_FILE 2>/dev/null || true"
echo "No listening key set — transcription and guest translation have no key; any stale $SECRET_FILE removed"
fi
ssh deploy-target "sudo systemctl daemon-reload"
"""
# #1011: the local HTTPS settings and the DNS token. `toJSON(secrets)` is
# already refused everywhere by LISTEN_SECRET_RE.
TLS_WORKFLOW = "deploy-site.yml"
TLS_STEP_NAME = "Configure local HTTPS"
TLS_STEP_IF = "${{ inputs.hardware }}"
TLS_REFERENCE = "secrets.PRESENTER_ACME_DNS_TOKEN"
TLS_REFERENCE_RE = re.compile(r"secrets\s*(?:\.\s*|\[\s*['\"])PRESENTER_ACME_DNS_TOKEN\b", re.IGNORECASE)
TLS_STEP_ENV = {
    "TLS_NAME": "${{ inputs.tls_name }}",
    "ACME_DIRECTORY": "${{ inputs.acme_directory }}",
    "TLS_PORT": "${{ inputs.tls_port }}",
    "TLS_BIND": "${{ inputs.tls_bind }}",
    "TLS_PROXY_PROTOCOL": "${{ inputs.tls_proxy_protocol }}",
    "ACME_CONTACT": "${{ vars.PRESENTER_ACME_CONTACT }}",
    "ACME_DNS_TOKEN": "${{ secrets.PRESENTER_ACME_DNS_TOKEN }}",
}
TLS_STEP_RUN = r"""
set -euo pipefail
SECRET_FILE=<ETC>/tls.env
if [ -n "$TLS_NAME" ]; then
case "$TLS_NAME" in *[!a-z0-9.-]*) echo "::error::tls_name must be a lowercase host name"; exit 1 ;; esac
case "$ACME_DIRECTORY" in *[!A-Za-z0-9:/._-]*) echo "::error::acme_directory must be a plain URL"; exit 1 ;; esac
case "$TLS_PORT" in *[!0-9]*) echo "::error::tls_port must be a port number"; exit 1 ;; esac
case "$TLS_BIND" in *[!0-9A-Fa-f.:]*) echo "::error::tls_bind must be an IP address"; exit 1 ;; esac
case "$TLS_PROXY_PROTOCOL" in ""|v2) ;; *) echo "::error::tls_proxy_protocol must be v2 or empty"; exit 1 ;; esac
case "$ACME_CONTACT" in *[!A-Za-z0-9@.+_-]*) echo "::error::PRESENTER_ACME_CONTACT must be one e-mail address"; exit 1 ;; esac
case "$ACME_DNS_TOKEN" in *[!A-Za-z0-9_-]*) echo "::error::PRESENTER_ACME_DNS_TOKEN holds a character no token has"; exit 1 ;; esac
ssh deploy-target "sudo install -d -m 755 <ETC>"
{
printf 'PRESENTER_TLS_NAME=%s\n' "$TLS_NAME"
[ -z "$ACME_DIRECTORY" ] || printf 'PRESENTER_ACME_DIRECTORY=%s\n' "$ACME_DIRECTORY"
[ -z "$TLS_PORT" ] || printf 'PRESENTER_TLS_PORT=%s\n' "$TLS_PORT"
[ -z "$TLS_BIND" ] || printf 'PRESENTER_TLS_BIND=%s\n' "$TLS_BIND"
[ -z "$TLS_PROXY_PROTOCOL" ] || printf 'PRESENTER_TLS_PROXY_PROTOCOL=%s\n' "$TLS_PROXY_PROTOCOL"
[ -z "$ACME_CONTACT" ] || printf 'PRESENTER_ACME_CONTACT=%s\n' "$ACME_CONTACT"
[ -z "$ACME_DNS_TOKEN" ] || printf 'PRESENTER_ACME_DNS_TOKEN=%s\n' "$ACME_DNS_TOKEN"
echo "# end of tls.env"
} | ssh deploy-target "sudo sh -c 'umask 077; new=$SECRET_FILE.new; trap \"rm -f \$new\" EXIT; trap \"exit 1\" HUP INT TERM; rm -f \$new; cat > \$new && test \"\$(tail -n 1 \$new)\" = \"# end of tls.env\" && mv -f \$new $SECRET_FILE'"
[ -n "$ACME_DNS_TOKEN" ] || echo "::warning::PRESENTER_ACME_DNS_TOKEN is not set: local HTTPS gets and renews no certificate"
echo "Local HTTPS for $TLS_NAME written to $SECRET_FILE (0600 root-only): token=${ACME_DNS_TOKEN:+set} port=${TLS_PORT:-443} bind=${TLS_BIND:-default} proxy=${TLS_PROXY_PROTOCOL:-none}"
else
ssh deploy-target "sudo rm -f $SECRET_FILE"
echo "No local HTTPS on this site; any stale $SECRET_FILE removed"
fi
ssh deploy-target "sudo systemctl daemon-reload"
"""
# The etc dir: a literal /etc/presenter[-site] or deploy-site.yml's input.
ETC_DIR_RE = re.compile(r"\$\{\{\s*env\.ETC_DIR\s*\}\}|/etc/presenter(?:-[a-z0-9]+)?(?=[/\"\s]|$)")

# #1009: a tunnel touched by a workflow step itself.
TUNNEL_TOUCH_RE = re.compile(
    r"\bcloudflared\s+service\s+(?:un)?install\b"
    r"|\bsystemctl\b[^\n;&|]*\b(?:stop|restart|try-restart|reload|reload-or-restart|kill|disable|mask)\b[^\n;&|]*\bcloudflared"
    r"|\bservice\s+cloudflared\S*\s+(?:stop|restart|reload|force-reload)\b"
    r"|\b(?:pkill|killall)\b[^\n;&|]*\bcloudflared"
)
# Any spelling GitHub accepts. `toJSON(secrets)`, which holds them all, is
# already forbidden everywhere by invariant 7.
TUNNEL_SECRET_RE = re.compile(r"secrets\s*(?:\.\s*|\[\s*['\"])CLOUDFLARED_CREDS", re.IGNORECASE)
_INSTALL_NAME = "Install & configure cloudflared (skipped if vars unset)"
_EMPTY_CHECK = """if [ -z "$TUNNEL_TOKEN" ]; then
echo "::error::<SECRET> secret is empty. Register the tunnel token in repo settings."
exit 1
fi
"""
_PIPE = """{
printf 'CLOUDFLARED_TOKEN=%q\\n' "$TUNNEL_TOKEN"
cat scripts/deploy/ensure_cloudflared.sh
} | ssh deploy-target "sudo bash -s -- <ARGS>"
"""
# The only steps that may hold a tunnel token: deploy-site.yml's two and
# pipeline.yml's. `run` is compared line by line without the indentation;
# change a step and its copy here together, in review.
TUNNEL_STEPS: list[dict[str, Any]] = [
    {
        "name": _INSTALL_NAME,
        "if": "${{ inputs.site == 'SNV' && vars.CLOUDFLARED_TUNNEL_ID_PROD != '' && vars.CLOUDFLARED_HOSTNAME_PROD != ''"
        " || inputs.site == 'PP' && vars.CLOUDFLARED_TUNNEL_ID_PP != '' && vars.CLOUDFLARED_HOSTNAME_PP != '' }}",
        "env": {
            "SITE_NAME": "${{ inputs.site }}",
            "TOKEN_PROD": "${{ inputs.site == 'SNV' && secrets.CLOUDFLARED_CREDS_PROD || '' }}",
            "TOKEN_PP": "${{ inputs.site == 'PP' && secrets.CLOUDFLARED_CREDS_PP || '' }}",
        },
        "run": """set -euo pipefail
case "$SITE_NAME" in
SNV) TUNNEL_TOKEN="$TOKEN_PROD"; SECRET_NAME=CLOUDFLARED_CREDS_PROD ;;
PP) TUNNEL_TOKEN="$TOKEN_PP"; SECRET_NAME=CLOUDFLARED_CREDS_PP ;;
*) echo "::error::no cloudflared service tunnel for site $SITE_NAME"; exit 1 ;;
esac
"""
        + _EMPTY_CHECK.replace("<SECRET>", "$SECRET_NAME")
        + _PIPE.replace("<ARGS>", "service"),
    },
    {
        "name": "Configure the PRBA tunnel (skipped if vars unset)",
        "if": "${{ inputs.site == 'PRBA' && vars.CLOUDFLARED_TUNNEL_ID_PRBA != '' && vars.CLOUDFLARED_HOSTNAME_PRBA != '' }}",
        "env": {"TUNNEL_TOKEN": "${{ secrets.CLOUDFLARED_CREDS_PRBA }}"},
        "run": "set -euo pipefail\n"
        + _EMPTY_CHECK.replace("<SECRET>", "CLOUDFLARED_CREDS_PRBA")
        + "scp -i ~/.ssh/id_deploy scripts/deploy/cloudflared-prba.service deploy-target:/tmp/cloudflared-prba.service\n"
        + _PIPE.replace("<ARGS>", "prba ${{ env.ETC_DIR }} /tmp/cloudflared-prba.service"),
    },
    {
        "name": _INSTALL_NAME,
        "if": "${{ vars.CLOUDFLARED_TUNNEL_ID_DEV != '' && vars.CLOUDFLARED_HOSTNAME_DEV != '' }}",
        "env": {"TUNNEL_TOKEN": "${{ secrets.CLOUDFLARED_CREDS_DEV }}"},
        "run": "set -euo pipefail\n"
        + _EMPTY_CHECK.replace("<SECRET>", "CLOUDFLARED_CREDS_DEV")
        + _PIPE.replace("<ARGS>", "service"),
    },
]

# #852 C7a: the live check of the listening providers, a job of its own.
SITE_WORKFLOW = "deploy-site.yml"
PROVIDER_WORKFLOW = "check-listen-providers.yml"
# `./`, `$/` or `owner/repo/` before it, and perhaps `@ref` after it.
CALL_RE = re.compile(r"(?:^|/)\.github/workflows/([^/@]+)(?:@.*)?$")
# The script or its module (`test_check_…`, its unit tests, is another word), or the endpoint.
PROVIDER_CHECK_RE = re.compile(r"(?<!\w)check_listen_providers\b|/listen/providers/check\b")
PROVIDER_INPUTS = ("deploy_host", "deploy_user", "http_port")
# The shared workflow's steps. `run` is compared line by line without the
# indentation, like TUNNEL_STEPS.
PROVIDER_STEPS: list[dict[str, Any]] = [
    {"uses": "actions/checkout@v4"},
    {
        "name": "Set up SSH for the check",
        "id": "ssh_setup",
        "env": {
            "DEPLOY_HOST": "${{ inputs.deploy_host }}",
            "DEPLOY_USER": "${{ inputs.deploy_user }}",
            "DEPLOY_SSH_KEY": "${{ secrets.deploy_ssh_key }}",
        },
        "run": r"""set -euo pipefail
umask 077
case "$DEPLOY_HOST" in '' | [!A-Za-z0-9]* | *[!A-Za-z0-9.-]*) echo "::error::bad deploy_host"; exit 1 ;; esac
case "$DEPLOY_USER" in '' | [!a-z]* | *[!a-z0-9-]*) echo "::error::bad deploy_user"; exit 1 ;; esac
if [ -z "$DEPLOY_SSH_KEY" ]; then echo "::error::the deploy SSH key of $DEPLOY_HOST is empty"; exit 1; fi
SSH_DIR="$RUNNER_TEMP/provider-check-ssh"
rm -rf "$SSH_DIR"
mkdir "$SSH_DIR"
cat > "$SSH_DIR/config" <<EOF
Host provider-check
    HostName $DEPLOY_HOST
    User $DEPLOY_USER
    IdentityFile "$SSH_DIR/id"
    IdentitiesOnly yes
    UserKnownHostsFile "$SSH_DIR/known_hosts"
    StrictHostKeyChecking yes
    BatchMode yes
    ConnectTimeout 10
EOF
printf '%s\n' "$DEPLOY_SSH_KEY" > "$SSH_DIR/id"
for attempt in 1 2 3 4 5; do
  if ssh-keyscan -T 5 "$DEPLOY_HOST" > "$SSH_DIR/known_hosts" 2>/dev/null && [ -s "$SSH_DIR/known_hosts" ]; then
    exit 0
  fi
  echo "ssh-keyscan attempt $attempt/5 failed, retrying in 3s..."
  sleep 3
done
echo "::error::ssh-keyscan failed after 5 attempts. Cannot verify host."
exit 1
""",
    },
    {
        "name": "Check the listening providers",
        "env": {
            "HTTP_PORT": "${{ inputs.http_port }}",
        },
        "run": 'python3 scripts/deploy/check_listen_providers.py "$RUNNER_TEMP/provider-check-ssh/config" provider-check "$HTTP_PORT"',
    },
]

# Words that run a LATER word as the command:
# wrapper -> (options that take an argument, positional words before the command).
WRAPPERS = {
    "sudo": ({"-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U"}, 0),
    "timeout": ({"-s", "--signal", "-k", "--kill-after"}, 1),
    "flock": ({"-w", "--timeout", "-E", "--conflict-exit-code"}, 1),
    "env": ({"-u", "--unset", "-C", "--chdir", "-S", "--split-string"}, 0),
    "nice": ({"-n", "--adjustment"}, 0),
    "exec": ({"-a"}, 0),
    "time": ({"-f", "--format", "-o", "--output"}, 0),
    "nohup": (set(), 0),
    "command": (set(), 0),
}
SSH_ARG_OPTIONS = {"-b", "-c", "-D", "-E", "-e", "-F", "-I", "-i", "-J", "-L", "-l", "-m", "-O", "-o", "-p", "-Q", "-R", "-S", "-W", "-w", "-B"}
# Shell keywords that may precede a command on the same line.
KEYWORDS = {"if", "then", "else", "elif", "do", "while", "until", "!", "{", "("}
LOOP_WORDS = {"for", "while", "until"}
COMMAND_SEPARATORS = {";", "&&", "||", "|", "do", "then", "else"}


@dataclass(frozen=True)
class Violation:
    workflow: str
    job: str
    step: str
    message: str

    def render(self) -> str:
        return f"::error file={self.workflow}::[{self.job}] {self.step}: {self.message}"


def _script(step: dict[str, Any]) -> str:
    """The step's ``run`` script with shell comment lines blanked out.

    Comments routinely MENTION ``ssh-keyscan`` / ``ssh deploy-target`` while
    explaining the code; only executable lines may count. Blanking (not
    deleting) keeps the relative order of what remains intact. Backslash
    continuations are joined first so one logical command is one line.
    """
    joined = re.sub(r"\\\n", " ", str(step.get("run", "")))
    lines = joined.splitlines()
    return "\n".join("" if line.lstrip().startswith("#") else line for line in lines)


def _step_name(step: dict[str, Any], index: int) -> str:
    return str(step.get("name") or step.get("id") or f"step #{index + 1}")


def _setup_violations(workflow: str, job: str, name: str, step: dict[str, Any]) -> list[Violation]:
    out: list[Violation] = []
    script = _script(step)
    if not step.get("id"):
        out.append(Violation(workflow, job, name, "SSH setup step writing `Host deploy-target` must have an `id` so recovery steps can gate on its outcome (#795)"))
    alias_at = ALIAS_HOST_RE.search(script)
    write = None
    for m in CONFIG_WRITE_RE.finditer(script):
        if alias_at is None or m.start() < alias_at.start():
            write = m
    if write is None:
        out.append(Violation(workflow, job, name, "cannot find the `cat > ~/.ssh/config` write of the `Host deploy-target` block"))
        return out
    if write.group(1) == ">>":
        out.append(Violation(workflow, job, name, "`Host deploy-target` must be written with `cat > ~/.ssh/config` (truncate), not appended — an appended block leaves a stale alias from another job first in the file (#795)"))
    keyscan = KEYSCAN_RE.search(script)
    if keyscan is not None and keyscan.start() < write.start():
        out.append(Violation(workflow, job, name, "`~/.ssh/config` (Host deploy-target) is written AFTER ssh-keyscan — a keyscan failure leaves the previous job's alias (another host) in place (#795); write the config first"))
    return out


def check_job(workflow: str, job: str, spec: dict[str, Any]) -> list[Violation]:
    steps = spec.get("steps") or []
    violations: list[Violation] = []
    setup_id: str | None = None
    for index, step in enumerate(steps):
        if not isinstance(step, dict):
            continue
        name = _step_name(step, index)
        script = _script(step)
        if ALIAS_HOST_RE.search(script):
            violations.extend(_setup_violations(workflow, job, name, step))
            setup_id = str(step["id"]) if step.get("id") else None
            continue
        if not REMOTE_USE_RE.search(script):
            continue
        condition = str(step.get("if", ""))
        if not STATUS_FN_RE.search(condition):
            continue  # implicit success(): skipped once any earlier step failed
        if setup_id is None:
            violations.append(Violation(workflow, job, name, f"uses `{ALIAS}` with `if: {condition}` but no preceding SSH setup step with an `id` exists to gate on (#795)"))
            continue
        gate = re.compile(r"steps\." + re.escape(setup_id) + r"""\.outcome\s*==\s*(['"])success\1""")
        # `||` would let the status function alone satisfy the condition, so a
        # gate OR-ed in gates nothing — require a pure `&&` conjunction.
        if not gate.search(condition) or "||" in condition:
            violations.append(Violation(workflow, job, name, f"uses `{ALIAS}` with `if: {condition}` — must also require `&& steps.{setup_id}.outcome == 'success'` (no `||`) so it never runs after the SSH setup failed (#795)"))
    return violations


def _option_takes_next(word: str, takes_arg: set[str]) -> bool:
    """Does option `word` consume the NEXT word? A long or two-letter option:
    when it is in `takes_arg`. A combined short flag (`-iu`, `-uroot`): scan its
    letters — the first one that takes an argument either is the last letter
    (`-iu user`: the next word is the value) or has its value attached
    (`-uroot`, `-oStrictHostKeyChecking=no`: nothing more to consume)."""
    if word.startswith("--") or len(word) <= 2:
        return word.split("=", 1)[0] in takes_arg and "=" not in word
    for index, letter in enumerate(word[1:], start=1):
        if "-" + letter in takes_arg:
            return index == len(word) - 1
    return False


def _skip_options(words: list[str], takes_arg: set[str]) -> list[str]:
    """Drop leading options (and the values of those that take one)."""
    while words and words[0].startswith("-") and words[0] != "-":
        words = words[2:] if _option_takes_next(words[0], takes_arg) else words[1:]
    return words


def _command_words(words: list[str]) -> list[str]:
    """Strip a leading `ssh [options] host`, shell keywords, `VAR=value`
    prefixes and wrapper commands (`sudo -u x`, `timeout 600`, `env A=1`,
    `flock /lock`, `su user -c`, `bash -c`, ...) so the first word left is the
    command that really runs."""
    while words:
        head = words[0]
        if head == "ssh":
            words = _skip_options(words[1:], SSH_ARG_OPTIONS)[1:]  # options, then the host
        elif head in KEYWORDS or ENV_ASSIGN_RE.match(head):
            words = words[1:]
        elif head in ("su", "runuser"):
            at = next((i for i, word in enumerate(words) if word in ("-c", "--command")), None)
            words = words[at + 1 :] if at is not None else []
        elif head in ("bash", "sh") and len(words) > 1 and words[1].startswith("-"):
            words = _skip_options(words[1:], set())
        elif head in WRAPPERS:
            takes_arg, positional = WRAPPERS[head]
            words = _skip_options(words[1:], takes_arg)[positional:]
            if words and words[0] in ("-c", "--command"):  # flock <lock> -c '<cmd>'
                words = words[1:]
        else:
            break
    return words


def _waits_for_health(script: str) -> bool:
    """True when a `/healthz` request sits INSIDE a for / while / until loop —
    the retry wait for the new service, not a single probe. A loop word only
    counts in command position (so `echo waiting for x` opens nothing); the
    word after `ssh [options] host` is in command position."""
    tokens = re.findall(r"&&|\|\||[;|]|[^\s;|&]+", script.replace("\n", " ; ").replace('"', " ").replace("'", " "))
    loops = 0
    command_position = True
    index = 0
    while index < len(tokens):
        token = tokens[index]
        if command_position and token == "ssh":
            rest = _skip_options(tokens[index + 1 :], SSH_ARG_OPTIONS)
            index = len(tokens) - len(rest) + 1  # past the host word
            continue
        if command_position and token in LOOP_WORDS:
            loops += 1
        elif command_position and token == "done":
            loops = max(loops - 1, 0)
        if "/healthz" in token and loops > 0:
            return True
        command_position = token in COMMAND_SEPARATORS or token in KEYWORDS
        index += 1
    return False


def _tool_runs(script: str) -> list[tuple[str, bool]]:
    """Every deploy tool the script EXECUTES, as (tool, staged) — not the ones
    `cp` / `chmod` / `mv` merely name. A command is a `&&` / `||` / `;` / `|`
    segment of a line with the quotes dropped and `${{ … }}` expressions as one
    word. `$VAR` / `${VAR}` resolve from the script's plain `VAR=value`
    assignments, a relative `./tool` against the last `cd` of the script, and
    `staged` = the path goes through `staging.new/`."""
    runs: list[tuple[str, bool]] = []
    cwd = ""
    variables: dict[str, str] = {}
    for line in script.splitlines():
        line = re.sub(r"\$\{\{.*?\}\}", "EXPR", line).replace('"', " ").replace("'", " ")
        for segment in re.split(r"&&|\|\||;|\|", line):
            raw = segment.split()
            if raw and raw[0] in ("export", "local", "readonly", "declare"):
                raw = raw[1:]
            if raw and all(ENV_ASSIGN_RE.match(word) for word in raw):
                for word in raw:  # `NEW_INGEST=/opt/.../ingest_bibles` → resolve "$NEW_INGEST" later
                    name, value = word.split("=", 1)
                    variables[name] = value
                continue
            words = _command_words(raw)
            if not words:
                continue
            if words[0] == "cd":
                cwd = words[1] if len(words) > 1 else ""
                continue
            command = re.sub(
                r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?",
                lambda match: variables.get(match.group(1), match.group(0)),
                words[0],
            )
            tool = command.rsplit("/", 1)[-1]
            if tool not in TOOLS:
                continue
            absolute = command.startswith("/") or command.startswith("EXPR/")
            path = command if absolute else f"{cwd}/{command}"
            runs.append((tool, "staging.new/" in path))
    return runs


def check_staged_tools(workflow: str, job: str, spec: dict[str, Any]) -> list[Violation]:
    """Invariants 3 and 4: deploy tools in a staged deploy job (#851 D1)."""
    steps = [step for step in spec.get("steps") or [] if isinstance(step, dict)]
    scripts = [_script(step) for step in steps]
    swap = next((i for i, script in enumerate(scripts) if SWAP_RE.search(script)), None)
    if swap is None:
        return []
    violations: list[Violation] = []
    healthy = False
    for index, (step, script) in enumerate(zip(steps, scripts)):
        name = _step_name(step, index)
        runs = _tool_runs(script)
        if index < swap:
            for tool, staged in runs:
                if not staged:
                    violations.append(Violation(workflow, job, name, f"runs `{tool}` from the deploy dir before the swap step — that is the PREVIOUS release's binary; run `staging.new/{tool}` or move the step after the swap (#851 D1)"))
        if any(tool == "ingest_bibles" for tool, _ in runs) and (index <= swap or not healthy):
            violations.append(Violation(workflow, job, name, "runs ingest_bibles before the new service answered `/healthz` after the swap — it migrates the database (an aborted deploy leaves the old service unable to boot) and would race the new service's migration run; move it after the step that waits for `/healthz` (#851 D1)"))
        if index > swap and _waits_for_health(script):
            healthy = True
    return violations


def _branch_filter_reaches_dev(spec: Any) -> bool:
    """Would a push / pull_request / workflow_run filter fire for `dev`?
    No filter = every branch; a tag-only filter = no branch. `branches` globs
    are matched with fnmatch (`**`, `d*`); `branches-ignore` fires unless a
    pattern matches dev."""
    if not isinstance(spec, dict):
        return True
    has_tags = spec.get("tags") is not None or spec.get("tags-ignore") is not None
    has_branches = spec.get("branches") is not None or spec.get("branches-ignore") is not None
    if has_tags and not has_branches:
        return False  # a tag-only push never fires for a branch push
    branches = spec.get("branches")
    if branches is not None:
        patterns = branches if isinstance(branches, list) else [branches]
        return any(fnmatch.fnmatchcase("dev", str(pattern).replace("**", "*")) for pattern in patterns)
    ignored = spec.get("branches-ignore")
    if ignored is not None:
        patterns = ignored if isinstance(ignored, list) else [ignored]
        return not any(fnmatch.fnmatchcase("dev", str(pattern).replace("**", "*")) for pattern in patterns)
    return True


def _runs_on_dev_push(document: dict[Any, Any]) -> bool:
    """Does a push to dev start this workflow — directly (`on: push`, a list
    holding push, a push filter that matches dev) or through `workflow_run`
    (chained after another workflow: conservatively yes, unless its own branch
    filter excludes dev)?"""
    # PyYAML reads the bare key `on` as the boolean True.
    triggers = document.get("on", document.get(True))
    if isinstance(triggers, str):
        triggers = {triggers: None}
    elif isinstance(triggers, list):
        triggers = {str(name): None for name in triggers}
    if not isinstance(triggers, dict):
        return False
    return any(
        name in triggers and _branch_filter_reaches_dev(triggers[name])
        for name in ("push", "workflow_run")
    )


def check_companion_deploys(workflow: str, job: str, spec: dict[str, Any]) -> list[Violation]:
    """Invariant 5: no Companion deploy in a workflow every dev push runs."""
    violations: list[Violation] = []
    for index, step in enumerate(spec.get("steps") or []):
        if isinstance(step, dict) and COMPANION_DEPLOY_RE.search(_script(step)):
            violations.append(Violation(workflow, job, _step_name(step, index), "deploys / restarts Companion or reaches a production Companion host from a workflow that runs on every push to dev — Companion runs only on the production hosts, so this restarts the operators' Companion whenever a dev push lands; ship the module with the release (deploy.yml / release.yml)"))
    return violations


def check_runner_image(workflow: str, job: str, spec: dict[str, Any]) -> list[Violation]:
    """#964: a GitHub-hosted job names a fixed image, never ``ubuntu-latest``.

    ``ubuntu-latest`` rolled to Ubuntu 26.04 (glibc 2.43) and the release
    binary built there could not start on SNV / PP (Ubuntu 24.04, glibc 2.39).
    """
    runs_on = spec.get("runs-on")
    labels = runs_on if isinstance(runs_on, list) else [runs_on]
    if any(str(label).strip() == "ubuntu-latest" for label in labels):
        return [Violation(workflow, job, "runs-on", "runs on `ubuntu-latest`, a moving image (it became Ubuntu 26.04 / glibc 2.43, and the binary built there cannot start on SNV / PP's Ubuntu 24.04) — pin `ubuntu-24.04`, the deploy targets' OS (#964)")]
    return []


def _normalized_run(run: str) -> tuple[list[str], set[str]]:
    """A `run` script as its lines with only the INDENTATION removed (trailing
    whitespace and inner blank lines stay: either can break a backslash line join),
    the etc dir replaced by `<ETC>`; plus the set of etc dirs it named (one
    step must name ONE etc dir)."""
    etc_dirs: set[str] = set()

    def etc(match: re.Match[str]) -> str:
        etc_dirs.add(match.group(0))
        return "<ETC>"

    lines = [ETC_DIR_RE.sub(etc, line.lstrip()) for line in str(run).strip("\n").splitlines()]
    return lines, etc_dirs


def _listen_step_problem(step: dict[str, Any]) -> str | None:
    """Why a step that carries a listening secret is not the canonical one."""
    if step.get("name") != LISTEN_STEP_NAME:
        return f"carries the `{LISTEN_SECRET}` secret but is not the `{LISTEN_STEP_NAME}` step — the key belongs only there"
    if set(step) != {"name", "env", "run"}:
        return "must have exactly the keys `name`, `env`, `run` (no `if:`, `shell:`, `continue-on-error:`, `working-directory:` …)"
    env = {str(name): str(value) for name, value in (step.get("env") or {}).items()}
    if env != LISTEN_STEP_ENV:
        return f"`env` must be exactly {LISTEN_STEP_ENV} (the secret under one name, nothing else)"
    lines, etc_dirs = _normalized_run(step.get("run", ""))
    canonical, _ = _normalized_run(LISTEN_STEP_RUN)
    if lines != canonical:
        return "differs from the canonical step (LISTEN_STEP_RUN in check_deploy_workflows.py): 0600 via `umask 077` over ssh stdin, `rm -f` on an empty secret, the key never echoed — change both together, in review"
    if len(etc_dirs) != 1:
        return f"names more than one etc dir ({', '.join(sorted(etc_dirs))}) — the directory created and the file written must be the same"
    return None


def _carries_secret(value: Any, secret: re.Pattern[str] = LISTEN_SECRET_RE) -> bool:
    """Does this YAML value reach the secret (any spelling GitHub accepts)?
    Every key and scalar is searched as its own text (a `repr` would escape the
    quotes of `secrets['…']`)."""
    if isinstance(value, dict):
        return any(_carries_secret(key, secret) or _carries_secret(item, secret) for key, item in value.items())
    if isinstance(value, list):
        return any(_carries_secret(item, secret) for item in value)
    return bool(secret.search(str(value)))


def _trace_settings(where: str, holder: dict[str, Any]) -> list[str]:
    """Settings that would trace a step's commands (and the key) into the log."""
    found: list[str] = []
    shell = ((holder.get("defaults") or {}).get("run") or {}).get("shell") if isinstance(holder.get("defaults"), dict) else None
    if shell is not None:
        found.append(f"{where} `defaults.run.shell: {shell}`")
    env = holder.get("env")
    if isinstance(env, dict):
        found.extend(f"{where} env `{name}`" for name in env if str(name) in TRACE_ENV)
    return found


def check_listen_env(workflow: str, job: str, spec: dict[str, Any], document: dict[Any, Any] | None = None) -> list[Violation]:
    """Invariant 7: a presenter service deploy writes `listen.env` the one
    canonical way, before the start, and the secret reaches nothing else in
    the job (#852 C3-8)."""
    steps = [step for step in spec.get("steps") or [] if isinstance(step, dict)]
    scripts = [_script(step) for step in steps]
    start = next((i for i, script in enumerate(scripts) if SERVICE_DEPLOY_RE.search(script)), None)
    violations: list[Violation] = []
    outside_steps = {key: value for key, value in spec.items() if key != "steps"}
    if _carries_secret(outside_steps):
        violations.append(Violation(workflow, job, "job", f"the job's own keys (env, container, services, …) carry the `{LISTEN_SECRET}` secret — every step would see the key (#852 C3-8)"))
    carriers = [i for i, step in enumerate(steps) if _carries_secret(step)]
    for index in carriers:
        name = _step_name(steps[index], index)
        problem = _listen_step_problem(steps[index])
        if problem:
            violations.append(Violation(workflow, job, name, f"{problem} (#852 C3-8)"))
        if start is not None and index > start:
            violations.append(Violation(workflow, job, name, "writes `listen.env` AFTER the service start — the started service never reads it (#852 C3-8)"))
    if carriers:
        traces = _trace_settings("job", spec) + _trace_settings("workflow", document or {})
        if traces:
            violations.append(Violation(workflow, job, LISTEN_STEP_NAME, f"runs the key step under {', '.join(traces)} — a traced or replaced shell prints the key (#852 C3-8)"))
    if start is not None and not any(steps[i].get("name") == LISTEN_STEP_NAME for i in carriers):
        violations.append(Violation(workflow, job, _step_name(steps[start], start), f"deploys the presenter service but has no `{LISTEN_STEP_NAME}` step writing `listen.env` from `{LISTEN_SECRET}` — the transcription key never reaches this site (#852 C3-8)"))
    return violations


def _tls_step_problem(workflow: str, step: dict[str, Any]) -> str | None:
    """Why a step that carries the DNS token is not the canonical one."""
    if os.path.basename(workflow) != TLS_WORKFLOW or step.get("name") != TLS_STEP_NAME:
        return f"carries `{TLS_REFERENCE}`, but the token belongs only in the `{TLS_STEP_NAME}` step of {TLS_WORKFLOW}"
    if set(step) != {"name", "if", "env", "run"} or step["if"] != TLS_STEP_IF:
        return f"must have exactly the keys `name`, `if: {TLS_STEP_IF}`, `env`, `run`"
    if {str(name): str(value) for name, value in (step.get("env") or {}).items()} != TLS_STEP_ENV:
        return f"`env` must be exactly {TLS_STEP_ENV}"
    lines, _ = _normalized_run(step.get("run", ""))
    if lines != _normalized_run(TLS_STEP_RUN)[0]:
        return "differs from the canonical step (TLS_STEP_RUN in check_deploy_workflows.py): change both together, in review"
    return None


def check_tls_env(workflow: str, job: str, spec: dict[str, Any], document: dict[Any, Any]) -> list[Violation]:
    """Invariant 8: the DNS token reaches only the canonical step that writes
    `tls.env`, before the service start (#1011)."""
    steps = [step for step in spec.get("steps") or [] if isinstance(step, dict)]
    start = next((i for i, step in enumerate(steps) if SERVICE_DEPLOY_RE.search(_script(step))), None)
    carriers = [i for i, step in enumerate(steps) if _carries_secret(step, TLS_REFERENCE_RE)]
    violations: list[Violation] = []

    def flag(where: str, message: str) -> None:
        violations.append(Violation(workflow, job, where, f"{message} (#1011)"))

    if _carries_secret({key: value for key, value in spec.items() if key != "steps"}, TLS_REFERENCE_RE):
        flag("job", f"the job's own keys carry `{TLS_REFERENCE}`: every step would see the token")
    for index in carriers:
        problem = _tls_step_problem(workflow, steps[index])
        if problem:
            flag(_step_name(steps[index], index), problem)
        if start is not None and index > start:
            flag(_step_name(steps[index], index), "writes `tls.env` AFTER the service start: the started service never reads it")
    traces = _trace_settings("job", spec) + _trace_settings("workflow", document)
    if carriers and traces:
        flag(TLS_STEP_NAME, f"handles the token under {', '.join(traces)}: a traced or replaced shell prints it")
    if os.path.basename(workflow) == TLS_WORKFLOW and start is not None and not carriers:
        flag(_step_name(steps[start], start), f"has no `{TLS_STEP_NAME}` step: switching local HTTPS off would leave its settings on the host")
    return violations


def check_workflow_secret(workflow: str, document: dict[Any, Any]) -> list[Violation]:
    """Invariant 7: the listening secrets never sit in workflow-level keys."""
    outside_jobs = {key: value for key, value in document.items() if key != "jobs"}
    if _carries_secret(outside_jobs):
        return [Violation(workflow, "workflow", "env", f"workflow-level keys carry the `{LISTEN_SECRET}` secret — every job would see the key (#852 C3-8)")]
    if _carries_secret(outside_jobs, TLS_REFERENCE_RE):
        return [Violation(workflow, "workflow", "env", f"workflow-level keys carry `{TLS_REFERENCE}`: every job would see the token (#1011)")]
    return []


def _without_indentation(step: dict[str, Any]) -> dict[str, Any]:
    """The step with only the indentation of its `run` removed: trailing
    whitespace and blank lines stay, both can change what the shell reads."""
    lines = [line.lstrip() for line in str(step.get("run", "")).strip("\n").splitlines()]
    return {**step, "run": lines}


def check_tunnels(workflow: str, job: str, spec: dict[str, Any], document: dict[Any, Any]) -> list[Violation]:
    """Invariant 9: only ensure_cloudflared.sh touches a tunnel, and only the
    approved steps hold its token (#1009)."""
    violations: list[Violation] = []
    approved = [_without_indentation(step) for step in TUNNEL_STEPS]
    carriers: list[str] = []
    for index, step in enumerate(spec.get("steps") or []):
        if not isinstance(step, dict):
            continue
        name = _step_name(step, index)
        carries = _carries_secret(step, TUNNEL_SECRET_RE)
        if carries:
            carriers.append(name)
        if TUNNEL_TOUCH_RE.search(_script(step)):
            violations.append(Violation(workflow, job, name, "reinstalls, restarts or stops a Cloudflare tunnel on every run, which cuts the public hostname (90 s on 2026-11-29) — use scripts/deploy/ensure_cloudflared.sh, which leaves a running tunnel with an unchanged token alone (#1009)"))
        elif carries and _without_indentation(step) not in approved:
            violations.append(Violation(workflow, job, name, "carries a `CLOUDFLARED_CREDS` secret but is not exactly one of the approved steps (TUNNEL_STEPS in check_deploy_workflows.py: name, if, env, run and nothing else) — change both together, in review (#1009)"))
    outside_steps = {key: value for key, value in spec.items() if key != "steps"}
    if _carries_secret(outside_steps, TUNNEL_SECRET_RE):
        violations.append(Violation(workflow, job, "job", "the job's own keys carry a `CLOUDFLARED_CREDS` secret — every step would see the token (#1009)"))
    if carriers:
        traces = _trace_settings("job", spec) + _trace_settings("workflow", document)
        if traces:
            violations.append(Violation(workflow, job, carriers[0], f"runs a tunnel token step under {', '.join(traces)} — a traced or replaced shell prints the token (#1009)"))
    return violations


def check_workflow_tunnel_secret(workflow: str, document: dict[Any, Any]) -> list[Violation]:
    """Invariant 9: a tunnel token never sits in workflow-level keys."""
    outside_jobs = {key: value for key, value in document.items() if key != "jobs"}
    if _carries_secret(outside_jobs, TUNNEL_SECRET_RE):
        return [Violation(workflow, "workflow", "env", "workflow-level keys carry a `CLOUDFLARED_CREDS` secret — every job would see the token (#1009)")]
    return []


def _needs(spec: dict[str, Any]) -> list[str]:
    needs = spec.get("needs") or []
    return [needs] if isinstance(needs, str) else [str(need) for need in needs]


def _called(spec: dict[str, Any]) -> str | None:
    """The file name of the workflow a job calls, in any spelling GitHub accepts."""
    match = CALL_RE.search(str(spec.get("uses") or ""))
    return match.group(1) if match else None


def _provider_call_problems(check: dict[str, Any], sites: dict[str, dict[str, Any]]) -> list[str]:
    """What is wrong with one call of the provider check workflow."""
    problems: list[str] = []
    extra = set(check) - {"name", "needs", "uses", "with", "secrets"}
    if extra:
        problems.append(f"has the keys {sorted(extra)}: only name, needs, uses, with and secrets are allowed, so nothing changes when it runs or whether it counts")
    needs = _needs(check)
    if len(needs) != 1 or needs[0] not in sites:
        return [*problems, f"needs {needs}: it must need exactly one job, the deploy of its own site"]
    site = sites[needs[0]].get("with") or {}
    if check.get("with") != {name: site.get(name) for name in PROVIDER_INPUTS}:
        problems.append(f"its `with` must be exactly {', '.join(PROVIDER_INPUTS)} with the values of the job `{needs[0]}`")
    key = "DEPLOY_SSH_KEY_PP" if site.get("site") == "PP" else "DEPLOY_SSH_KEY"
    if check.get("secrets") != {"deploy_ssh_key": f"${{{{ secrets.{key} }}}}"}:
        problems.append(f"its only secret must be deploy_ssh_key = the site's own secrets.{key}")
    return problems


def check_provider_calls(workflow: str, jobs: dict[Any, Any]) -> list[Violation]:
    """Invariant 10: one provider check per site deploy, and nothing needs it."""
    specs = {str(job): spec for job, spec in jobs.items() if isinstance(spec, dict)}
    sites = {job: spec for job, spec in specs.items() if _called(spec) == SITE_WORKFLOW}
    checks = {job: spec for job, spec in specs.items() if _called(spec) == PROVIDER_WORKFLOW}
    found = [(job, problem) for job, spec in checks.items() for problem in _provider_call_problems(spec, sites)]
    for job, spec in {**sites, **checks}.items():
        local = f"./.github/workflows/{_called(spec)}"
        if spec["uses"] != local:
            found.append((job, f"`uses: {spec['uses']}` must be written `{local}`: the run's own commit, and one spelling to check"))
    for job, spec in specs.items():
        needed = sorted(set(_needs(spec)) & set(checks))
        if needed:
            found.append((job, f"needs {needed}: a failed provider check would skip it"))
    for site in sites:
        count = sum(site in _needs(spec) for spec in checks.values())
        if count != 1:
            found.append((site, f"has {count} provider checks (jobs that call {PROVIDER_WORKFLOW}), it must have exactly one"))
    return [Violation(workflow, job, "job", f"{problem} (#852 C7a)") for job, problem in found]


def check_provider_steps(workflow: str, job: str, spec: dict[str, Any], document: dict[Any, Any]) -> list[Violation]:
    """Invariant 10: where the provider check runs, and exactly how."""
    steps = [step for step in spec.get("steps") or [] if isinstance(step, dict)]
    if os.path.basename(workflow) != PROVIDER_WORKFLOW:
        return [
            Violation(workflow, job, _step_name(step, index), f"checks the listening providers outside {PROVIDER_WORKFLOW}: a refused provider key would fail this job and skip the jobs that need it (#852 C7a)")
            for index, step in enumerate(steps)
            if PROVIDER_CHECK_RE.search(_script(step))
        ]
    found: list[str] = []
    # PyYAML reads the key `on` as True.
    if set(document) - {"name", "on", True, "jobs"}:
        found.append("the workflow may have only name, on and jobs: an `env` or `defaults` could print the key, a `concurrency` could cancel a deploy")
    if len(document.get("jobs") or {}) != 1 or set(spec) != {"name", "runs-on", "permissions", "timeout-minutes", "steps"}:
        found.append("must be the workflow's only job, with name, runs-on, permissions, timeout-minutes and steps")
    if spec.get("runs-on") != "self-hosted" or spec.get("permissions") != {"contents": "read"}:
        found.append("must run on self-hosted, like the deploys, with contents: read only")
    if [_without_indentation(step) for step in steps] != [_without_indentation(step) for step in PROVIDER_STEPS]:
        found.append("its steps are not exactly the approved ones (PROVIDER_STEPS in check_deploy_workflows.py): they hold the deploy key and must leave the runner's shared ~/.ssh alone (#795) — change both together, in review")
    return [Violation(workflow, job, "job", f"{problem} (#852 C7a)") for problem in found]


def check_workflow(path: str, document: Any) -> list[Violation]:
    if not isinstance(document, dict):
        return []
    jobs = document.get("jobs") or {}
    on_dev_push = _runs_on_dev_push(document)
    violations: list[Violation] = check_workflow_secret(path, document)
    violations.extend(check_workflow_tunnel_secret(path, document))
    violations.extend(check_provider_calls(path, jobs))
    for job, spec in jobs.items():
        if isinstance(spec, dict):
            violations.extend(check_provider_steps(path, str(job), spec, document))
            violations.extend(check_job(path, str(job), spec))
            violations.extend(check_staged_tools(path, str(job), spec))
            violations.extend(check_runner_image(path, str(job), spec))
            violations.extend(check_tunnels(path, str(job), spec, document))
            violations.extend(check_listen_env(path, str(job), spec, document))
            violations.extend(check_tls_env(path, str(job), spec, document))
            if on_dev_push:
                violations.extend(check_companion_deploys(path, str(job), spec))
    return violations


def main(argv: list[str]) -> int:
    paths = argv or sorted(glob.glob(".github/workflows/*.yml"))
    if not paths:
        print("::error::no workflow files found", file=sys.stderr)
        return 1
    violations: list[Violation] = []
    for path in paths:
        with open(path, encoding="utf-8") as handle:
            violations.extend(check_workflow(path, yaml.safe_load(handle)))
    for violation in violations:
        print(violation.render())
    if violations:
        print(f"{len(violations)} deploy-workflow safety violation(s) (#795, #851 D1, #852 C3-8, #1009, #1011)", file=sys.stderr)
        return 1
    print(f"deploy-workflow SSH safety OK ({len(paths)} workflow file(s) checked)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
