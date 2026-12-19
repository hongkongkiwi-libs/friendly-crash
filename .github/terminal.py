"""Exercise the release example through a terminal without opening a browser."""
import os
import pathlib
import pty
import re
import select
import subprocess
import sys
import tempfile
import urllib.parse


def exercise(answer):
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, TMPDIR=tmp, PATH=tmp)
        env.pop("CI", None)
        opened = pathlib.Path(tmp, "opened")
        launcher = pathlib.Path(tmp, "xdg-open")
        launcher.write_text('#!/bin/sh\necho "$1" >> "$TMPDIR/opened"\n')
        launcher.chmod(0o700)
        master, slave = pty.openpty()
        try:
            output = ""
            with subprocess.Popen(["target/release/examples/crash"], stdin=slave,
                                  stderr=slave, env=env) as proc:
                try:
                    for line in answer.splitlines():
                        while not output.endswith("[Enter] Exit  "):
                            assert select.select([master], [], [], 10)[0], output
                            output += os.read(master, 8192).decode()
                        os.write(master, line + b"\n")
                        output += "\n"
                    assert proc.wait(timeout=10) == 101
                finally:
                    if proc.poll() is None:
                        proc.kill()
            assert "Open GitHub" in output, output
            report, = pathlib.Path(tmp).glob("friendly-crash-*.txt")
            assert "Example panic" not in report.read_text()
            if answer == b"y\n":
                url, = opened.read_text().splitlines()
            else:
                assert not opened.exists()
                if answer == b"\n":
                    assert "https://" not in output
                    return
                url = re.search(r"https://\S+", output).group()
            base, query = url.split("?", 1)
            assert base == "https://github.com/hongkongkiwi-libs/friendly-crash/issues/new"
            fields = urllib.parse.parse_qs(query)
            assert fields["title"][0].startswith("[Crash ")
            assert fields["body"] == [report.read_text()]
            assert "crash.rs:" in fields["body"][0]
            print(fields["title"][0], fields["body"][0])
        finally:
            os.close(master)
            os.close(slave)


exercise(b"\n")
exercise(b"p\n\n")
if sys.platform == "linux":
    exercise(b"y\n")
