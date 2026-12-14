from __future__ import annotations

import runpy
import ssl
from pathlib import Path

import pytest

CHECK = runpy.run_path(
    str(Path(__file__).resolve().parents[1] / "tools" / "imap_readonly_check.py")
)["check"]
ENV = {"SML_MAIL_CONFIG_VALID": "true", "SML_MAIL_AUTH_CODE": "synthetic-secret"}


class Connection:
    def __init__(self, failure=None):
        self.failure = failure
        self.calls = []

    def login(self, address, secret):
        self.calls.append(("login", address, secret))
        if self.failure == "login":
            raise ValueError("synthetic-secret in unexpected exception")
        return "OK", [b"private login reply"]

    def select(self, inbox, *, readonly):
        self.calls.append(("select", inbox, readonly))
        return ("NO" if self.failure == "select" else "OK"), [b"private mailbox response"]

    def logout(self):
        self.calls.append(("logout",))
        if self.failure == "logout":
            raise RuntimeError("private logout error")
        return "BYE", [b"private bye message"]


def test_uses_verified_tls_examine_and_logout_even_when_ingestion_disabled(capsys):
    connection = Connection()

    def connect(host, port, *, ssl_context, timeout):
        assert host == "imap.163.com" and port == 993 and timeout > 0
        assert ssl_context.verify_mode == ssl.CERT_REQUIRED and ssl_context.check_hostname
        assert ssl_context.minimum_version >= ssl.TLSVersion.TLSv1_2
        return connection

    assert CHECK({**ENV, "SML_MAIL_ENABLED": "false"}, connect) == "ok"
    assert connection.calls == [
        ("login", "savemyliver@163.com", "synthetic-secret"),
        ("select", "INBOX", True),
        ("logout",),
    ]
    assert capsys.readouterr() == ("", "")


@pytest.mark.parametrize(
    ("failure", "result", "commands"),
    [
        ("login", "authentication_failed", ["login", "logout"]),
        ("select", "readonly_examine_failed", ["login", "select", "logout"]),
        ("logout", "logout_failed", ["login", "select", "logout"]),
    ],
)
def test_failures_are_fixed_diagnostics_and_teardown_is_bounded(failure, result, commands, capsys):
    connection = Connection(failure)
    assert CHECK(ENV, lambda *args, **kwargs: connection) == result
    assert [call[0] for call in connection.calls] == commands
    assert capsys.readouterr() == ("", "")


@pytest.mark.parametrize(
    ("environment", "result"),
    [
        ({}, "invalid_configuration"),
        ({"SML_MAIL_CONFIG_VALID": "true"}, "missing_or_invalid_auth_code"),
        ({**ENV, "SML_MAIL_AUTH_CODE": "bad\nsecret"}, "missing_or_invalid_auth_code"),
    ],
)
def test_rejects_before_opening_network(environment, result):
    def unexpected(*args, **kwargs):
        pytest.fail("network constructed before validation")

    assert CHECK(environment, unexpected) == result


def test_connection_failure_is_redacted(capsys):
    def unavailable(*args, **kwargs):
        raise OSError("private server response with account details")

    assert CHECK(ENV, unavailable) == "tls_connection_failed"
    assert capsys.readouterr() == ("", "")
