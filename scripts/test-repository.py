"""Check packaging and repository safeguards without publishing or contacting a model."""

import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile


ROOT = Path(__file__).resolve().parents[1]
LICENSE = (ROOT / "LICENSE").read_bytes()


class RepositoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)

    def command(self, *args, ok=True, **env):
        result = subprocess.run(args, cwd=self.work, capture_output=True,
                                env={**os.environ, **env})
        self.assertEqual(result.returncode, 0 if ok else 1, result.stderr)
        return result.stdout

    def git(self, *args):
        return self.command("git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                            "-c", "commit.gpgSign=false", "-c", "core.hooksPath=/dev/null", *args)

    def test_release_sources(self):
        self.git("init", "-q", "-b", "main")
        self.git("commit", "--allow-empty", "-qm", "base")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        tag = "v1.2.3"
        ref = f"refs/tags/{tag}"
        check = ("bash", ROOT / "packaging/check-release-ref.sh")
        self.command(*check, "workflow_dispatch", "refs/heads/main", tag, ok=False)
        self.git("tag", "-a", tag, "-m", "example")
        self.command(*check, "push", ref, tag)
        self.command(*check, "workflow_dispatch", "refs/heads/main", tag)
        self.command(*check, "workflow_dispatch", "refs/heads/feature", tag, ok=False)
        self.command(*check, "push", "refs/tags/v1.2.4", tag, ok=False)
        self.git("commit", "--allow-empty", "-qm", "unmerged")
        self.git("tag", "v1.2.4")
        self.command(*check, "push", "refs/tags/v1.2.4", "v1.2.4", ok=False)
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.command(*check, "workflow_dispatch", "refs/heads/main", tag, ok=False)
        self.command(*check, "push", "refs/tags/v1.2.4", "v1.2.4")

    def test_private_paths(self):
        self.git("init", "-q")
        (self.work / ".gitignore").write_bytes((ROOT / ".gitignore").read_bytes())
        public = self.work / "examples/skills/demo/.agc/fixtures/cases.yaml"
        public.parent.mkdir(parents=True)
        public.touch()
        (self.work / ".env.example").touch()
        self.git("add", ".")
        self.assertIn(b"fixtures/cases.yaml", self.git("ls-files"))
        check = (sys.executable, ROOT / "scripts/check-public-files.py")
        self.command(*check)
        self.git("commit", "-qm", "public")
        base = self.git("rev-parse", "HEAD").decode().strip()
        for name in ["holdout/example", "examples/private-benchmarks/example",
                     ".agc/runtime/example", "local.key", ".env.local"]:
            sample = self.work / name
            sample.parent.mkdir(parents=True, exist_ok=True)
            sample.touch()
            self.git("check-ignore", "-q", name)
            self.git("add", "-f", name)
            self.command(*check, ok=False)
            self.git("commit", "-qm", "synthetic guard test")
            self.git("rm", "-q", name)
            self.git("commit", "-qm", "remove")
        self.command(*check)
        self.command(*check, ok=False, PUBLIC_FILES_BASE=base)

    def test_binary_archives(self):
        for binary, target in [("agc", "linux"), ("agc.exe", "windows")]:
            (self.work / binary).write_bytes(b"example")
            self.command("bash", ROOT / "packaging/publish-distribution.sh", "pack",
                         "v1.2.3", target, binary, "dist")
            base = self.work / "dist" / f"agentcarousel-v1.2.3-{target}"
            with tarfile.open(f"{base}.tar.gz") as archive:
                self.assertCountEqual(archive.getnames(), [binary, "LICENSE"])
                self.assertEqual(archive.extractfile("LICENSE").read(), LICENSE)
            if binary.endswith(".exe"):
                with zipfile.ZipFile(f"{base}.zip") as archive:
                    self.assertCountEqual(archive.namelist(), [binary, "LICENSE"])
                    self.assertEqual(archive.read("LICENSE"), LICENSE)

    def test_cargo_license(self):
        self.assertEqual((ROOT / "crates/agentcarousel/LICENSE").read_bytes(), LICENSE)
        files = subprocess.check_output(
            ["cargo", "package", "--locked", "--list", "--allow-dirty", "-p", "agentcarousel"],
            cwd=ROOT,
        )
        self.assertIn(b"LICENSE", files.splitlines())

    def test_homebrew_uses_the_release_checksums(self):
        sums = self.work / "SHA256SUMS"
        render = ("bash", ROOT / "packaging/update-homebrew.sh", "v1.2.3", "-")
        targets = ("aarch64-apple-darwin", "x86_64-apple-darwin",
                   "aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl")
        lines = [f"{i:064x}  agentcarousel-v1.2.3-{target}.tar.gz\n"
                 for i, target in enumerate(targets, 1)]
        sums.write_text("".join(lines))
        formula = self.command(*render, SHA256SUMS_FILE=str(sums)).decode()
        for line in lines:
            digest, filename = line.split()
            self.assertIn(f'{filename}"\n      sha256 "{digest}"', formula)
        sums.write_text("".join(lines[:-1]))
        self.command(*render, ok=False, SHA256SUMS_FILE=str(sums))


if __name__ == "__main__":
    unittest.main()
