"""A lost-key reset over the real hosted services: who may ask, one use, what goes and what stays."""
import argparse
from contextlib import ExitStack
from pathlib import Path
import secrets
import tempfile
import uuid

from test_rekey import ROOT, call, services


def run_test(root, stack, receiver, hosted):
    _, _, pg, key, _, auth_port, sms, vault = services(root, stack, receiver, hosted)

    def person():
        subject = str(uuid.uuid4())
        owner = sms("auth/exchange", key, {"subject": subject, "username": "fixture"}, "POST")["token"]
        device = call(auth_port, "/v1/account/exchange", key, {"subject": subject}, "POST")["token"]
        phone = sms("pair", owner, {}, "POST")["token"]
        sms("messages", phone, {"id": str(uuid.uuid4()), "sender": "papamo:encrypted:v1", "body": "x" * 40}, "POST", 201)
        account = pg.execute("SELECT id FROM accounts WHERE sg_subject=%s", (subject,)).fetchone()[0]
        pg.execute("INSERT INTO password_vault_backups VALUES(%s,3,%s)", (account, secrets.token_bytes(64)))
        pg.execute("INSERT INTO contact_cards(account_id,contact_id,manual_card) VALUES(%s,%s,'x')", (account, "a" * 64))
        vault(device, {"revision": 0, "items": ["A" * 40]}, "PUT", 204)
        call(auth_port, "/v1/inboxes", device, {"email": account_email(account)}, "POST")
        return subject, owner, device, phone, account

    def account_email(account):
        return f"person{account}@example.com"

    def held(account):
        return [pg.execute(f"SELECT count(*) FROM {table} WHERE account_id=%s", (account,)).fetchone()[0]
                for table in ("archived_messages", "contact_cards", "password_vault_backups", "sessions")]

    subject, owner, device, phone, account = person()
    _, other_owner, other_device, _, other = person()
    pg.execute("UPDATE accounts SET plan='plus' WHERE id=%s", (account,))
    untouched = held(other)

    # Only the site can ask for a link or use one.
    for token in (owner, phone):
        sms("auth/reset", token, {"subject": subject}, "POST", 401)
        sms("auth/reset/confirm", token, {"token": "0" * 64}, "POST", 401)
    call(auth_port, "/v1/account/reset", device, {"subject": subject}, "POST", 401)
    call(auth_port, "/v1/account/reset/mail", device, {"email": "a@example.com", "token": "0" * 64}, "POST", 401)

    first = sms("auth/reset", key, {"subject": subject}, "POST")["token"]
    sms("auth/reset", key, {"subject": subject}, "POST", 429)
    pg.execute("UPDATE vault_resets SET requested_at=now()-interval '2 minutes'")
    link = sms("auth/reset", key, {"subject": subject}, "POST")["token"]
    # A newer link replaces the older one, and an expired one is refused.
    sms("auth/reset/confirm", key, {"token": first}, "POST", 410)
    pg.execute("UPDATE vault_resets SET expires_at=now()")
    sms("auth/reset/confirm", key, {"token": link}, "POST", 410)
    pg.execute("UPDATE vault_resets SET expires_at=now()+interval '1 hour'")

    # Checking deletes nothing and leaves the link usable.
    before = held(account)
    for _ in range(2):
        assert sms("auth/reset/confirm", key, {"token": link, "check": True}, "POST")["subject"] == subject
    assert held(account) == before and min(before) > 0
    pg.execute("INSERT INTO archive_rekeys VALUES(%s,'b',%s,true)", (account, "0" * 64))
    sms("auth/reset/confirm", key, {"token": link}, "POST", 423)
    pg.execute("UPDATE archive_rekeys SET pending=false WHERE account_id=%s", (account,))

    call(auth_port, "/v1/account/reset", key, {"subject": subject}, "POST", 204)
    assert sms("auth/reset/confirm", key, {"token": link}, "POST")["subject"] == subject
    assert held(account) == [0, 0, 0, 0]
    sms("auth/reset/confirm", key, {"token": link}, "POST", 410)
    for token in (owner, phone):
        sms("me", token, status=401)
    vault(device, status=401)

    # The account, its plan and its connector address stay, and a new kit can start clean.
    assert pg.execute("SELECT plan,sms_key_version FROM accounts WHERE id=%s", (account,)).fetchone() == ("plus", 0)
    device = call(auth_port, "/v1/account/exchange", key, {"subject": subject}, "POST")["token"]
    assert vault(device)["revision"] == 0
    assert account_email(account) in str(call(auth_port, "/v1/inboxes", device))
    owner = sms("auth/exchange", key, {"subject": subject, "username": "fixture"}, "POST")["token"]
    sms("pair/shared-kit", owner, {}, "POST")

    # Nobody else is affected.
    assert held(other) == untouched
    sms("me", other_owner)
    assert vault(other_device)["revision"] == 1
    print("Reset permissions, single use, expiry, deletion and what stays all passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receiver", type=Path)
    parser.add_argument("hosted", type=Path, nargs="?", default=ROOT / "hosted/target/debug/psms-hosted")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp, ExitStack() as cleanup:
        run_test(Path(tmp), cleanup, args.receiver.resolve(), args.hosted.resolve())
