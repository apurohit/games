#!/usr/bin/env python3
"""Audit, rewrite and verify git history against a scrub rules file.

Every sensitive literal lives in the rules file passed with --rules, never in
this script, so the script itself can be published alongside the repository.

Subcommands:

    audit    report rule hits in reachable history, plus unreachable objects
    rewrite  rewrite every branch and tag, then purge unreachable objects
    verify   fail when a rule hit survives anywhere in the object store

Rules file format:

    {
      "content":  [["find", "replace"], ...],   # byte replacements in blobs
      "messages": [["find", "replace"], ...],   # commit/tag message rewrites
      "author":   {"name": "...", "email": "..."},
      "remove_paths": ["docs"],
      "prune_empty": true
    }

Rules are applied in list order, so put specific strings before catch-alls.
"""

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

ENV_PATH_RE = re.compile(r"(^|/)\.env$")
IDENT_RE = re.compile(rb"^(author|committer|tagger) (.*?) <(.*?)> \d+ [+-]\d+$", re.M)
UNREACHABLE_RE = re.compile(r"^(unreachable|dangling) (blob|commit|tree|tag) ([0-9a-f]{40,64})$")

TREE_HELPER = r'''
import json, os, shutil, sys

rules = json.load(open(sys.argv[1], encoding="utf-8"))

for target in rules.get("remove_paths", []):
    if os.path.islink(target) or os.path.isfile(target):
        os.remove(target)
    elif os.path.isdir(target):
        shutil.rmtree(target, ignore_errors=True)

pairs = [(find.encode(), repl.encode()) for find, repl in rules.get("content", [])]
if pairs:
    for root, dirs, files in os.walk("."):
        if ".git" in dirs:
            dirs.remove(".git")
        for name in files:
            path = os.path.join(root, name)
            if os.path.islink(path) or not os.path.isfile(path):
                continue
            with open(path, "rb") as handle:
                data = handle.read()
            new = data
            for find, repl in pairs:
                new = new.replace(find, repl)
            if new != data:
                with open(path, "wb") as handle:
                    handle.write(new)
'''

MSG_HELPER = r'''
import json, sys

rules = json.load(open(sys.argv[1], encoding="utf-8"))
data = sys.stdin.buffer.read()
for find, repl in rules.get("messages", []):
    data = data.replace(find.encode(), repl.encode())
sys.stdout.buffer.write(data)
'''


def fail(message, code=1):
    print(message, file=sys.stderr)
    sys.exit(code)


def run(args, cwd, input_bytes=None, check=True, env=None):
    proc = subprocess.run(
        args,
        cwd=cwd,
        input=input_bytes,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
    )
    if check and proc.returncode != 0:
        raise RuntimeError(
            "%s failed (%d): %s"
            % (" ".join(args), proc.returncode, proc.stderr.decode("utf-8", "replace").strip())
        )
    return proc


def git(cwd, *args, **kwargs):
    return run(["git", *args], cwd, **kwargs)


def text(proc):
    return proc.stdout.decode("utf-8", "replace")


def repo_root():
    proc = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    if proc.returncode != 0:
        fail("not inside a git work tree")
    return proc.stdout.decode().strip()


def load_rules(path):
    if not os.path.isfile(path):
        fail("rules file not found: %s" % path, 2)
    with open(path, encoding="utf-8") as handle:
        rules = json.load(handle)
    rules.setdefault("content", [])
    rules.setdefault("messages", [])
    rules.setdefault("remove_paths", [])
    rules.setdefault("prune_empty", True)
    rules.setdefault("author", {})
    return rules


def path_removed(path, remove_paths):
    return any(path == target or path.startswith(target + "/") for target in remove_paths)


def reachable_refs(cwd):
    return text(git(cwd, "for-each-ref", "--format=%(refname)", "refs/heads", "refs/tags")).split()


def reachable_objects(cwd):
    """[(sha, path-or-None)] for every object reachable from heads and tags."""
    refs = reachable_refs(cwd)
    if not refs:
        return []
    entries = []
    for line in text(git(cwd, "rev-list", "--objects", *refs)).splitlines():
        parts = line.split(" ", 1)
        entries.append((parts[0], parts[1] if len(parts) > 1 else None))
    return entries


def object_types(cwd, shas):
    kinds = {}
    if not shas:
        return kinds
    proc = run(
        ["git", "cat-file", "--batch-check=%(objectname) %(objecttype)"],
        cwd,
        input_bytes=("\n".join(shas) + "\n").encode(),
    )
    for line in text(proc).splitlines():
        parts = line.split()
        if len(parts) == 2:
            kinds[parts[0]] = parts[1]
    return kinds


def batch_objects(cwd, shas):
    """Read raw object payloads in one git process: [(sha, type, offset range)]."""
    if not shas:
        return None, []
    proc = run(
        ["git", "cat-file", "--batch"], cwd, input_bytes=("\n".join(shas) + "\n").encode()
    )
    buf = proc.stdout
    blocks = []
    pos = 0
    for sha in shas:
        newline = buf.find(b"\n", pos)
        if newline < 0:
            break
        header = buf[pos:newline].split()
        pos = newline + 1
        if len(header) != 3:
            continue  # missing object, no payload follows
        blocks.append((sha, header[1].decode("utf-8", "replace"), pos, pos + int(header[2])))
        pos += int(header[2]) + 1
    return buf, blocks


def line_at(buf, start, end, index):
    newline = buf.rfind(b"\n", start, index)
    line_start = start if newline < 0 else newline + 1
    line_end = buf.find(b"\n", index, end)
    if line_end < 0:
        line_end = end
    return buf[line_start:line_end].decode("utf-8", "replace").strip()[:200]


def scan_blobs(cwd, shas, content_rules):
    """[{'sha', 'rule', 'line'}] for every blob containing a content rule."""
    hits = []
    needles = [(find, find.encode()) for find, _ in content_rules if find]
    if not needles or not shas:
        return hits
    buf, blocks = batch_objects(cwd, shas)
    if buf is None:
        return hits
    for sha, kind, start, end in blocks:
        if kind != "blob":
            continue
        for find, needle in needles:
            index = buf.find(needle, start, end)
            if index >= 0:
                hits.append({"sha": sha, "rule": find, "line": line_at(buf, start, end, index)})
    return hits


def scan_meta(cwd, shas, message_rules, author):
    """Rule hits and identity counts across commit and tag objects."""
    hits = []
    identities = {}
    needles = [(find, find.encode()) for find, _ in message_rules if find]
    if not shas:
        return hits, identities
    buf, blocks = batch_objects(cwd, shas)
    if buf is None:
        return hits, identities
    for sha, kind, start, end in blocks:
        if kind not in ("commit", "tag"):
            continue
        split = buf.find(b"\n\n", start, end)
        body = split + 2 if split >= 0 else start
        for find, needle in needles:
            index = buf.find(needle, body, end)
            if index >= 0:
                hits.append(
                    {
                        "sha": sha,
                        "kind": kind,
                        "rule": find,
                        "line": line_at(buf, body, end, index),
                    }
                )
        for match in IDENT_RE.finditer(buf[start:end]):
            role = match.group(1).decode()
            key = (role, match.group(2).decode("utf-8", "replace"), match.group(3).decode("utf-8", "replace"))
            identities[key] = identities.get(key, 0) + 1
    return hits, identities


def expected_identity(author):
    return (author.get("name", ""), author.get("email", ""))


def unreachable_objects(cwd):
    proc = git(cwd, "fsck", "--no-reflogs", "--unreachable", check=False)
    found = set()
    for line in (proc.stdout + proc.stderr).decode("utf-8", "replace").splitlines():
        match = UNREACHABLE_RE.match(line.strip())
        if match:
            found.add((match.group(2), match.group(3)))
    return sorted(found, key=lambda item: (item[0], item[1]))


def cell(value):
    return str(value).replace("|", "\\|")


def table(headers, rows):
    out = ["| " + " | ".join(headers) + " |", "|" + "---|" * len(headers)]
    for row in rows:
        out.append("| " + " | ".join(cell(value) for value in row) + " |")
    return out


def section(lines, headers, rows, empty="None."):
    lines.extend(table(headers, rows) if rows else [empty])
    lines.append("")


def cmd_audit(args):
    repo = repo_root()
    rules = load_rules(args.rules)
    author = rules.get("author", {})
    entries = reachable_objects(repo)
    paths = {sha: path for sha, path in entries if path is not None}
    shas = [sha for sha, _ in entries]
    kinds = object_types(repo, shas)
    blob_shas = [sha for sha in shas if kinds.get(sha) == "blob"]
    meta_shas = [sha for sha in shas if kinds.get(sha) in ("commit", "tag")]

    content_hits = scan_blobs(repo, blob_shas, rules["content"])
    message_hits, identities = scan_meta(repo, meta_shas, rules["messages"], author)

    removed = sorted({path for path in paths.values() if path_removed(path, rules["remove_paths"])})
    env_paths = sorted({path for path in paths.values() if ENV_PATH_RE.search(path)})

    dedup = {}
    for hit in content_hits:
        key = (hit["rule"], paths.get(hit["sha"], hit["sha"]))
        dedup.setdefault(key, hit["line"])
    content_rows = [("`%s`" % rule, "`%s`" % (paths.get(sha, sha)), line) for (rule, sha), line in dedup.items()]

    message_dedup = {}
    for hit in message_hits:
        message_dedup.setdefault((hit["rule"], hit["sha"]), hit["line"])
    message_rows = [
        ("`%s`" % rule, "`%s`" % sha, line) for (rule, sha), line in message_dedup.items()
    ]

    wanted = expected_identity(author)
    identity_rows = []
    for (role, name, email), count in sorted(identities.items(), key=lambda item: -item[1]):
        status = "ok" if (name, email) == wanted else "**leak**"
        identity_rows.append(("`%s`" % role, name, email, count, status))

    lines = ["# History scrub audit", ""]
    lines.append("- repo: `%s`" % repo)
    lines.append(
        "- reachable: %d objects (%d blobs, %d commits/tags)"
        % (len(entries), len(blob_shas), len(meta_shas))
    )
    lines.append(
        "- rules: %d content, %d messages, remove %s"
        % (
            len(rules["content"]),
            len(rules["messages"]),
            ", ".join("`%s`" % p for p in rules["remove_paths"]) or "none",
        )
    )
    lines.append("- expected identity: `%s <%s>`" % wanted)
    lines.append("")

    lines.append("## Content leaks")
    lines.append("")
    section(lines, ["rule", "path", "first matching line"], content_rows)

    lines.append("## Commit/tag message leaks")
    lines.append("")
    section(lines, ["rule", "object", "first matching line"], message_rows)

    lines.append("## Identities")
    lines.append("")
    section(lines, ["role", "name", "email", "commits/tags", "status"], identity_rows)

    lines.append("## Removed paths present in reachable trees")
    lines.append("")
    section(lines, ["path"], [("`%s`" % path,) for path in removed])

    lines.append("## `.env` paths in reachable trees")
    lines.append("")
    section(lines, ["path"], [("`%s`" % path,) for path in env_paths])

    if args.include_unreachable:
        unreachable = unreachable_objects(repo)
        blobs = [sha for kind, sha in unreachable if kind == "blob"]
        metas = [sha for kind, sha in unreachable if kind in ("commit", "tag")]
        blob_hits = scan_blobs(repo, blobs, rules["content"])
        meta_hits, meta_ids = scan_meta(repo, metas, rules["messages"], author)
        rows = []
        seen = set()
        for hit in blob_hits:
            key = (hit["sha"], hit["rule"])
            if key not in seen:
                seen.add(key)
                rows.append(("blob", "`%s`" % hit["sha"], "`%s`" % hit["rule"], hit["line"]))
        for hit in meta_hits:
            key = (hit["sha"], hit["rule"])
            if key not in seen:
                seen.add(key)
                rows.append((hit["kind"], "`%s`" % hit["sha"], "`%s`" % hit["rule"], hit["line"]))
        lines.append("## Unreachable objects")
        lines.append("")
        lines.append(
            "- count: %d objects (%d blobs, %d commits/tags, %d others)"
            % (len(unreachable), len(blobs), len(metas), len(unreachable) - len(blobs) - len(metas))
        )
        leaked = [key for key in meta_ids if (key[1], key[2]) != wanted]
        if leaked:
            for role, name, email in leaked:
                rows.append(("identity", "", "`%s <%s>`" % (name, email), role))
        lines.append("")
        section(lines, ["type", "object", "rule", "first matching line"], rows)
    else:
        lines.append("## Unreachable objects")
        lines.append("")
        lines.append("Not scanned (pass --include-unreachable).")
    lines.append("")
    print("\n".join(lines))
    return 0


def cmd_verify(args):
    repo = repo_root()
    rules = load_rules(args.rules)
    author = rules.get("author", {})
    wanted = expected_identity(author)
    findings = []

    listing = text(git(repo, "cat-file", "--batch-all-objects", "--batch-check=%(objectname) %(objecttype)"))
    objects = [line.split() for line in listing.splitlines() if line]
    blob_shas = [parts[0] for parts in objects if len(parts) == 2 and parts[1] == "blob"]
    meta_shas = [parts[0] for parts in objects if len(parts) == 2 and parts[1] in ("commit", "tag")]

    for hit in scan_blobs(repo, blob_shas, rules["content"]):
        findings.append("blob %s rule %r: %s" % (hit["sha"][:12], hit["rule"], hit["line"]))

    message_hits, identities = scan_meta(repo, meta_shas, rules["messages"], author)
    for hit in message_hits:
        findings.append("%s %s rule %r: %s" % (hit["kind"], hit["sha"][:12], hit["rule"], hit["line"]))
    for (role, name, email), count in sorted(identities.items()):
        if (name, email) != wanted:
            findings.append(
                "identity %s %r <%s> on %d objects (expected %r <%s>)"
                % (role, name, email, count, wanted[0], wanted[1])
            )

    entries = reachable_objects(repo)
    paths = {path for _, path in entries if path is not None}
    for path in sorted(paths):
        if path_removed(path, rules["remove_paths"]):
            findings.append("removed path present: %s" % path)
        if ENV_PATH_RE.search(path):
            findings.append("env path present: %s" % path)

    if findings:
        for finding in findings:
            print(finding)
        print("%d findings" % len(findings))
        return 1
    print("0 findings (%d objects scanned)" % len(objects))
    return 0


def backup_repo(repo, rules_path):
    parent = os.path.dirname(repo)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    backup = os.path.join(parent, "games-scrub-backup-%s" % stamp)
    suffix = 2
    while os.path.exists(backup):
        backup = os.path.join(parent, "games-scrub-backup-%s-%d" % (stamp, suffix))
        suffix += 1
    os.makedirs(backup)
    bundle = os.path.join(backup, "pre-scrub.bundle")
    archive = os.path.join(backup, "pre-scrub-git.tar.gz")
    if run(["git", "bundle", "create", bundle, "--all"], repo, check=False).returncode != 0:
        fail("backup bundle failed; aborting", 5)
    if subprocess.run(["tar", "-czf", archive, ".git"], cwd=repo).returncode != 0:
        fail("backup archive failed; aborting", 5)
    restore = os.path.join(backup, "RESTORE.md")
    with open(restore, "w", encoding="utf-8") as handle:
        handle.write(
            "cd %s\nrm -rf .git\ntar -xzf %s -C .\ngit reset --hard\n" % (repo, archive)
        )
    return backup


def cmd_rewrite(args):
    if not args.yes:
        fail("refusing to rewrite history without --yes", 2)
    repo = repo_root()
    rules = load_rules(args.rules)
    rules_path = os.path.abspath(args.rules)
    author = rules.get("author", {})
    if not author.get("name") or not author.get("email"):
        fail("rules file must set author.name and author.email", 2)
    if not rules["content"] and not rules["messages"]:
        fail("rules file has no content or message rules", 2)

    if text(git(repo, "status", "--porcelain", "--untracked-files=no")).strip():
        fail("working tree has tracked changes; commit or stash them first", 3)
    if text(git(repo, "for-each-ref", "--format=%(refname)", "refs/original")).strip():
        fail("refs/original exists; clear it before rewriting", 4)

    old_tip = text(git(repo, "rev-parse", "HEAD")).strip()
    backup = backup_repo(repo, rules_path)
    print("backup: %s" % backup)

    tmpdir = tempfile.mkdtemp(prefix="scrub-")
    tree_helper = os.path.join(tmpdir, "tree_filter.py")
    msg_helper = os.path.join(tmpdir, "msg_filter.py")
    with open(tree_helper, "w", encoding="utf-8") as handle:
        handle.write(TREE_HELPER)
    with open(msg_helper, "w", encoding="utf-8") as handle:
        handle.write(MSG_HELPER)

    env_filter = "; ".join(
        "export %s=%s" % (key, shlex.quote(value))
        for key, value in (
            ("GIT_AUTHOR_NAME", author["name"]),
            ("GIT_AUTHOR_EMAIL", author["email"]),
            ("GIT_COMMITTER_NAME", author["name"]),
            ("GIT_COMMITTER_EMAIL", author["email"]),
        )
    )
    command = ["git", "filter-branch", "--force"]
    if rules.get("prune_empty", True):
        command.append("--prune-empty")
    command += [
        "--tree-filter",
        "python3 %s %s" % (shlex.quote(tree_helper), shlex.quote(rules_path)),
        "--msg-filter",
        "python3 %s %s" % (shlex.quote(msg_helper), shlex.quote(rules_path)),
        "--env-filter",
        env_filter,
        "--",
        "--branches",
        "--tags",
    ]

    env = dict(os.environ, FILTER_BRANCH_SQUELCH_WARNING="1")
    proc = subprocess.run(command, cwd=repo, env=env)
    if proc.returncode != 0:
        print(
            "filter-branch failed (%d). Restore with:\n"
            "  cd %s\n  rm -rf .git\n  tar -xzf %s/pre-scrub-git.tar.gz -C .\n  git reset --hard"
            % (proc.returncode, repo, backup),
            file=sys.stderr,
        )
        print("helpers kept at %s" % tmpdir, file=sys.stderr)
        return 5

    with open(os.path.join(backup, "content-diff.txt"), "wb") as handle:
        diff = subprocess.run(["git", "diff", old_tip, "main", "--stat"], cwd=repo, stdout=handle)
        if diff.returncode != 0:
            fail("content diff failed; history is rewritten, backup at %s" % backup, 5)
    new_tip = text(git(repo, "rev-parse", "HEAD")).strip()
    with open(os.path.join(backup, "old-tip.txt"), "w", encoding="utf-8") as handle:
        handle.write(new_tip + "\n")

    for ref in text(git(repo, "for-each-ref", "--format=%(refname)", "refs/original")).split():
        git(repo, "update-ref", "-d", ref)
    git(repo, "update-ref", "-d", "refs/remotes/origin/main", check=False)
    git(repo, "update-ref", "--no-deref", "-d", "refs/remotes/origin/HEAD", check=False)
    git(repo, "reflog", "expire", "--expire=now", "--all")
    git(repo, "gc", "--prune=now")
    git(repo, "prune", "--expire=now")
    shutil.rmtree(tmpdir, ignore_errors=True)

    print("backup:  %s" % backup)
    print("old tip: %s" % old_tip)
    print("new tip: %s" % new_tip)
    print("commits: %s" % text(git(repo, "rev-list", "--count", "main")).strip())
    print("content diff: %s/content-diff.txt" % backup)
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    subs = parser.add_subparsers(dest="command", required=True)

    audit = subs.add_parser("audit", help="report rule hits in history")
    audit.add_argument("--rules", required=True)
    audit.add_argument("--include-unreachable", action="store_true")
    audit.set_defaults(func=cmd_audit)

    rewrite = subs.add_parser("rewrite", help="rewrite branches and tags")
    rewrite.add_argument("--rules", required=True)
    rewrite.add_argument("--yes", action="store_true")
    rewrite.set_defaults(func=cmd_rewrite)

    verify = subs.add_parser("verify", help="fail on surviving rule hits")
    verify.add_argument("--rules", required=True)
    verify.set_defaults(func=cmd_verify)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
