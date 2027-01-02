#!/usr/bin/env python3
"""Reject reserved paths in the Git index and, in CI, each incoming commit."""

import os
import re
import subprocess
import sys


PRIVATE = re.compile(
    rb"(^|/)\.?(?:holdouts?|held[-_]?out|private[-_]benchmarks?)(?:[./_-]|$)"
    rb"|(^|/)\.agc/(?:drafts|evidence|runs|reports|cache|trust|runtime|batch_state|suites)/"
    rb"|(^|/)\.env(?:$|\.(?!example$))"
    rb"|\.(?:pem|key|p12|pfx)$",
    re.IGNORECASE,
)


def check(*args):
    paths = subprocess.check_output(["git", *args]).split(b"\0")
    if any(PRIVATE.search(path) for path in paths):
        # Even a file name can identify a private case.
        sys.exit("Private evaluation, run or credential path detected. Review locally before pushing.")


if __name__ == "__main__":
    check("ls-files", "--cached", "-z")
    base = os.environ.get("PUBLIC_FILES_BASE")
    if base and base.strip("0"):
        if not re.fullmatch(r"[0-9a-f]{40}", base):
            sys.exit("Invalid base revision for public file check.")
        check("log", "--format=", "--no-renames", "--diff-filter=ACMT", "--name-only",
              "-z", "-m", f"{base}..HEAD", "--")
