"""Daedalus Python's unittest runner: `python -m daedalus_unittest [NAMES...]` runs the
named tests (`tests.test_cart`, `tests.test_cart.CartTest.test_add`), or discovers them
all, prints as unittest does, and writes each result as JSON for the Tests window to the
file named by DAEDALUS_TEST_REPORT."""

import inspect
import json
import os
import sys
import time
import traceback
import unittest


class _Result(unittest.TextTestResult):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.examples = []
        self._start = {}

    def _place(self, test):
        method = getattr(test, test._testMethodName, None) if hasattr(test, "_testMethodName") else None
        if method is not None:
            # Past decorators such as skip, to the test as it is written.
            method = inspect.unwrap(getattr(method, "__func__", method))
        try:
            file = inspect.getsourcefile(method or type(test))
            lines, line = inspect.getsourcelines(method or type(test))
        except (TypeError, OSError):
            return None, None
        # Past the decorators, to the `def` the IDE marks.
        for i, text in enumerate(lines[:40]):
            if text.lstrip().startswith(("def ", "async def ", "class ")):
                return file, line + i
        return file, line

    def _add(self, test, status, err=None, reason=""):
        file, line = self._place(test)
        cls = type(test)
        message, backtrace = reason, []
        if err is not None:
            kind, value, tb = err
            message = "".join(traceback.format_exception_only(kind, value)).strip()
            message += "\n\n" + self._exc_info_to_string(err, test)
            backtrace = [
                "%s:%d:in %s" % (f.filename, f.lineno, f.name) for f in reversed(traceback.extract_tb(tb))
            ]
        self.examples.append(
            {
                "file": file or "",
                "line": line,
                "groups": [cls.__name__],
                "name": getattr(test, "_testMethodName", str(test)),
                "status": status,
                "millis": (time.monotonic() - self._start.get(test.id(), time.monotonic())) * 1000.0,
                "message": message,
                "backtrace": backtrace,
            }
        )

    def startTest(self, test):
        self._start[test.id()] = time.monotonic()
        super().startTest(test)

    def addSuccess(self, test):
        super().addSuccess(test)
        self._add(test, "passed")

    def addFailure(self, test, err):
        super().addFailure(test, err)
        self._add(test, "failed", err)

    def addError(self, test, err):
        super().addError(test, err)
        if isinstance(test, unittest.TestCase):
            self._add(test, "failed", err)

    def addSkip(self, test, reason):
        super().addSkip(test, reason)
        self._add(test, "skipped", reason=reason)

    def addExpectedFailure(self, test, err):
        super().addExpectedFailure(test, err)
        self._add(test, "passed")

    def addUnexpectedSuccess(self, test):
        super().addUnexpectedSuccess(test)
        self._add(test, "failed", reason="It passed, but was expected to fail.")


def _write(examples, errors):
    target = os.environ.get("DAEDALUS_TEST_REPORT")
    if target:
        with open(target, "w", encoding="utf-8") as f:
            json.dump({"examples": examples, "errors": errors}, f)


try:
    from django.test.runner import DiscoverRunner
except ImportError:  # Not a Django project.
    DiscoverRunner = None

if DiscoverRunner is not None:

    class DjangoRunner(DiscoverRunner):
        """Django's own test runner (test database, settings), reporting to the IDE:
        `manage.py test --testrunner daedalus_unittest.DjangoRunner`."""

        def get_resultclass(self):
            return _Result

        def run_suite(self, suite, **kwargs):
            result = super().run_suite(suite, **kwargs)
            _write(getattr(result, "examples", []), [])
            return result


def main(names):
    sys.path.insert(0, os.getcwd())
    loader = unittest.TestLoader()
    errors = []
    if names:
        suite = unittest.TestSuite()
        for n in names:
            try:
                suite.addTests(loader.loadTestsFromName(n))
            except Exception:
                errors.append("%s\n%s" % (n, traceback.format_exc()))
    else:
        start = "tests" if os.path.isdir("tests") else ("test" if os.path.isdir("test") else ".")
        suite = loader.discover(start, top_level_dir=".")
    errors.extend("Loading\n%s" % e for e in getattr(loader, "errors", []))
    runner = unittest.TextTestRunner(resultclass=_Result, verbosity=2, stream=sys.stdout)
    result = runner.run(suite)
    _write(result.examples, errors)
    return 0 if result.wasSuccessful() and not errors else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
