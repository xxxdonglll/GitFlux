"""In-memory protocol. OS isolation, not this wrapper, confines the code."""
import contextlib
import io
import sys
import traceback
from pathlib import Path

scope = {p.name[3:]: p.read_bytes() for p in Path(".").glob("in-*")}
for name in ("base", "left", "right", "current", "candidate"):
    scope.setdefault(name, None)
out = io.StringIO()
with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
    try:
        exec(compile(Path("action.txt").read_text("utf-8"), "action", "exec"), scope)
        data = scope.get("result", b"")
        if not isinstance(data, bytes):
            raise TypeError("result must be bytes")
    except BaseException:
        data = b""
        traceback.print_exc(limit=5)
report = out.getvalue()[:15000].encode("utf-8", "replace")
sys.stdout.buffer.write(b"GFOUT\0" + len(report).to_bytes(4, "little") + report + data)
