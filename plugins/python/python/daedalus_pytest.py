"""Daedalus Python's pytest plugin: writes each test's result as JSON for the Tests
window, to the file named by DAEDALUS_TEST_REPORT. Loaded with `-p daedalus_pytest`;
it changes nothing else in the run."""

import json
import os
import time

_examples = []
_errors = []
_started = {}
_sources = {}


def _def_line(path, line):
    """The line of `def` at or after `line` (from 0): pytest gives a decorated test the
    line of its first decorator, the IDE marks the `def`. From 1."""
    if path not in _sources:
        try:
            with open(path, encoding="utf-8") as f:
                _sources[path] = f.read().splitlines()
        except OSError:
            _sources[path] = []
    lines = _sources[path]
    for i in range(line, min(line + 40, len(lines))):
        text = lines[i].lstrip()
        if text.startswith(("def ", "async def ", "class ")):
            return i + 1
    return line + 1


def _parts(nodeid):
    """`tests/test_cart.py::TestCart::test_x[1-2]` -> file, classes, name."""
    parts = nodeid.split("::")
    return parts[0], parts[1:-1], parts[-1] if len(parts) > 1 else parts[0]


def _backtrace(report):
    out = []
    longrepr = getattr(report, "longrepr", None)
    entries = getattr(getattr(longrepr, "reprtraceback", None), "reprentries", None) or []
    for entry in reversed(entries):
        loc = getattr(entry, "reprfileloc", None)
        if loc is not None:
            out.append("%s:%d:in test" % (loc.path, loc.lineno))
    crash = getattr(longrepr, "reprcrash", None)
    if crash is not None:
        out.append("%s:%d:in test" % (crash.path, crash.lineno))
    return out


def _message(report):
    crash = getattr(getattr(report, "longrepr", None), "reprcrash", None)
    text = getattr(report, "longreprtext", "") or ""
    if crash is not None and crash.message:
        # The reason first, then the whole story pytest tells.
        return crash.message + ("\n\n" + text if text else "")
    return text


def pytest_runtest_logstart(nodeid, location):
    _started[nodeid] = time.monotonic()


def pytest_runtest_logreport(report):
    # One result per test: the call, or a setup that failed or skipped it, or a
    # teardown that failed.
    if report.when == "call" or (report.when == "setup" and not report.passed) or (
        report.when == "teardown" and report.failed
    ):
        if report.when == "teardown" and any(e["id"] == report.nodeid for e in _examples):
            for e in _examples:
                if e["id"] == report.nodeid:
                    e["status"] = "failed"
                    e["message"] = _message(report)
                    e["backtrace"] = _backtrace(report)
            return
        file, groups, name = _parts(report.nodeid)
        path, line = report.location[0], report.location[1]
        status = "passed" if report.passed else ("skipped" if report.skipped else "failed")
        if hasattr(report, "wasxfail"):
            status = "skipped" if report.skipped else "passed"
        _examples.append(
            {
                "id": report.nodeid,
                "file": path or file,
                "line": None if line is None else _def_line(_whole(path or file), line),
                "groups": groups,
                "name": name,
                "status": status,
                "millis": report.duration * 1000.0,
                "message": _message(report) if status == "failed" else "",
                "backtrace": _backtrace(report) if status == "failed" else [],
            }
        )


_root = [os.getcwd()]


def _whole(path):
    return path if os.path.isabs(path) else os.path.join(_root[0], path)


def pytest_sessionstart(session):
    _root[0] = str(session.config.rootpath)


def pytest_collectreport(report):
    if report.failed:
        _errors.append("%s\n%s" % (report.nodeid or "Collecting", getattr(report, "longreprtext", "")))


def pytest_sessionfinish(session, exitstatus):
    target = os.environ.get("DAEDALUS_TEST_REPORT")
    if not target:
        return
    root = str(session.config.rootpath)
    for e in _examples:
        if not os.path.isabs(e["file"]):
            e["file"] = os.path.join(root, e["file"])
    with open(target, "w", encoding="utf-8") as f:
        json.dump({"examples": _examples, "errors": _errors}, f)
