"""Operator half of the shared-kit switch. Only ciphertext crosses this process."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import sys
import uuid

import psycopg

# Keep primary keys, timestamps, read state and attachment relationships in place.
FIELDS = (
    ("archived_messages", ("id",), "body"),
    ("contact_cards", ("contact_id",), "manual_card"),
    ("contact_cards", ("contact_id",), "phone_card"),
    ("chats", ("id",), "envelope"),
    ("message_reactions", ("id",), "envelope"),
    ("message_attachments", ("message_id", "idx"), "envelope"),
    ("outbox", ("id",), "envelope"),
)


class Refused(Exception):
    pass


def require(condition, reason):
    if not condition:
        raise Refused(reason)


def fingerprint(value):
    return hashlib.sha256(json.dumps(value, separators=(",", ":"), sort_keys=True).encode()).hexdigest()


def account(pg, subject):
    row = pg.execute("SELECT id,sms_key_version FROM accounts WHERE sg_subject=%s", (subject,)).fetchone()
    require(row, "Unknown SMS account.")
    return row


def eligible(pg, owner):
    blocked = pg.execute("""SELECT EXISTS(SELECT FROM sessions WHERE account_id=%s AND scope='upload'
      AND expires_at>now() AND (client IS DISTINCT FROM 'Android' OR NOT supports_shared_kit))""", (owner,)).fetchone()[0]
    require(not blocked, "A paired phone still requires the original kit or has not confirmed support. Archive kept on its original kit.")


def sms_cells(pg, owner):
    cells = []
    for table, keys, col in FIELDS:
        ids = ",".join(keys)
        extra = " AND sender='papamo:encrypted:v1'" if table == "archived_messages" else ""
        for row in pg.execute(f"SELECT {ids},{col} FROM {table} WHERE account_id=%s AND {col} IS NOT NULL{extra} ORDER BY {ids}", (owner,)):
            cells.append((table, keys, col, row[:-1], row[-1]))
    return cells


def snapshot(pg, auth, subject, owner):
    cells = sms_cells(pg, owner)
    require(auth.execute("SELECT 1 FROM accounts WHERE subject=?", (subject,)).fetchone(), "Matching pAutofill account is missing.")
    row = auth.execute("""SELECT v.revision,v.ciphertext FROM authenticator_vaults v
       JOIN accounts a ON a.owner=v.owner WHERE a.subject=?""", (subject,)).fetchone()
    payload = row[1] if row else None
    array = payload is not None and payload.startswith("[")
    items = json.loads(payload) if array else ([payload] if payload is not None else [])
    require(isinstance(items, list) and all(isinstance(v, str) for v in items), "Invalid authenticator snapshot.")
    source = fingerprint([subject, cells, row])
    return cells, array, {"subject": subject, "source": source, "sms": [c[-1] for c in cells], "authenticators": items}


def inventory_digest(bundle):
    digest = hashlib.sha256()
    for key in ("sms", "authenticators"):
        digest.update(len(bundle[key]).to_bytes(8, "big"))
        for item in bundle[key]:
            digest.update(item.encode("ascii"))
            digest.update(b"\0")
    return digest.hexdigest()


def encrypted_list(data, expected):
    require(isinstance(data, list) and len(data) == len(expected), "Record count changed.")
    for new, old in zip(data, expected):
        # AES-GCM rotation preserves length. Reject truncation and accidental reuse.
        require(isinstance(new, str) and new != old and len(new) == len(old)
                and len(base64.b64decode(new, validate=True)) >= 28, "Invalid replacement envelope.")


def export(pg, auth, subject, path):
    owner, version = account(pg, subject)
    require(version != 2, "This SMS archive already uses a shared kit.")
    eligible(pg, owner)
    _, _, bundle = snapshot(pg, auth, subject, owner)
    with path.open("x") as file:
        json.dump(bundle, file, separators=(",", ":"))


def finish_auth(auth, subject, batch, data, array):
    guard = auth.execute("SELECT batch,pending FROM authenticator_rekeys WHERE subject=?", (subject,)).fetchone()
    require(guard and guard[0] == batch, "Receiver journal differs from the SMS switch.")
    if not guard[1]:
        return
    payload = json.dumps(data, separators=(",", ":")) if array else (data[0] if data else None)
    if payload is not None:
        require(auth.execute("""UPDATE authenticator_vaults SET ciphertext=?,revision=revision+1
          WHERE owner=(SELECT owner FROM accounts WHERE subject=?)""", (payload, subject)).rowcount == 1, "Authenticator snapshot is unavailable.")
    auth.execute("UPDATE authenticator_rekeys SET pending=0 WHERE subject=?", (subject,))


def apply(pg, auth, subject, path, receipt):
    raw = path.read_bytes()
    require(receipt == hashlib.sha256(raw).hexdigest(), "Replacement differs from the kit owner's SHA-256 receipt.")
    data = json.loads(raw)
    del raw
    require(data.get("subject") == subject, "Replacement belongs to a different account.")
    for key in ("source", "sms_writer", "authenticator_writer"):
        require(isinstance(data.get(key), str) and re.fullmatch("[0-9a-f]{64}", data[key]), "Invalid replacement.")
    batch = fingerprint(data)
    # Lock before opening SQLite to give concurrent operators a single lock order.
    pg.execute("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
    owner, _ = account(pg, subject)
    pg.execute("SELECT pg_advisory_xact_lock(%s::bigint # 726195442::bigint)", (owner,))
    auth.execute("BEGIN IMMEDIATE")
    owner, version = account(pg, subject)
    saved = pg.execute("SELECT batch FROM archive_rekeys WHERE account_id=%s", (owner,)).fetchone()
    if saved:
        require(saved[0] == batch, "A different replacement has already been installed.")
        # Format of the old vault is retained, so this also works after finalization.
        row = auth.execute("SELECT ciphertext FROM authenticator_vaults WHERE owner=(SELECT owner FROM accounts WHERE subject=?)", (subject,)).fetchone()
        finish_auth(auth, subject, batch, data["authenticators"], bool(row and row[0].startswith("[")))
        auth.commit()
        pg.execute("UPDATE archive_rekeys SET pending=false WHERE account_id=%s", (owner,))
        return
    require(version != 2, "This archive already uses a shared kit.")
    eligible(pg, owner)
    cells, array, bundle = snapshot(pg, auth, subject, owner)
    require(data["source"] == bundle["source"], "The archive changed. Export and re-encrypt a fresh snapshot.")
    require(data.get("input_digest") == inventory_digest(bundle), "Owner export differs from the live inventory.")
    encrypted_list(data["sms"], bundle["sms"])
    encrypted_list(data["authenticators"], bundle["authenticators"])
    # The receiver fence survives a crash, even if the PostgreSQL transaction rolls back.
    auth.execute("""INSERT INTO authenticator_rekeys VALUES(?,?,?,1) ON CONFLICT(subject)
      DO UPDATE SET batch=excluded.batch,writer=excluded.writer,pending=1""", (subject, batch, data["authenticator_writer"]))
    auth.commit()
    for (table, keys, col, ids, _), new in zip(cells, data["sms"]):
        where = " AND ".join(f"{k}=%s" for k in keys)
        require(pg.execute(f"UPDATE {table} SET {col}=%s WHERE account_id=%s AND {where}", (new, owner, *ids)).rowcount == 1, "SMS inventory changed.")
    pg.execute("UPDATE accounts SET sms_key_version=2 WHERE id=%s", (owner,))
    pg.execute("INSERT INTO archive_rekeys(account_id,batch,writer,pending) VALUES(%s,%s,%s,true)", (owner, batch, data["sms_writer"]))
    pg.execute("DELETE FROM sessions WHERE account_id=%s AND scope IN ('upload','computer','autofill')", (owner,))
    pg.commit()
    auth.execute("BEGIN IMMEDIATE")
    finish_auth(auth, subject, batch, data["authenticators"], array)
    auth.commit()
    pg.execute("UPDATE archive_rekeys SET pending=false WHERE account_id=%s AND batch=%s", (owner, batch))


def cancel(pg, auth, subject):
    pg.execute("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
    owner, _ = account(pg, subject)
    pg.execute("SELECT pg_advisory_xact_lock(%s::bigint # 726195442::bigint)", (owner,))
    require(not pg.execute("SELECT 1 FROM archive_rekeys WHERE account_id=%s", (owner,)).fetchone(),
            "SMS has already switched. Finish with the same replacement.")
    auth.execute("BEGIN IMMEDIATE")
    auth.execute("DELETE FROM authenticator_rekeys WHERE subject=? AND pending=1", (subject,))
    auth.commit()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["export", "apply", "cancel"])
    parser.add_argument("subject", type=uuid.UUID)
    parser.add_argument("bundle", nargs="?", type=Path)
    parser.add_argument("--receiver-db", required=True, type=Path)
    parser.add_argument("--sha256", help="replacement receipt from the kit owner (apply)")
    args = parser.parse_args()
    if args.action != "cancel" and not args.bundle:
        parser.error("An encrypted bundle path is required.")
    if args.action == "apply" and not args.sha256:
        parser.error("Apply requires --sha256 from the owner.")
    os.umask(0o077)
    # libpq uses the operator's PGSERVICE / pgpass. Never put credentials in argv.
    with psycopg.connect("") as pg, sqlite3.connect(args.receiver_db.resolve().as_uri() + "?mode=rw", uri=True) as auth:
        if args.action == "export":
            pg.execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            auth.execute("BEGIN")
            export(pg, auth, str(args.subject), args.bundle)
        elif args.action == "apply":
            apply(pg, auth, str(args.subject), args.bundle, args.sha256)
        else:
            cancel(pg, auth, str(args.subject))
    print({"export":"Encrypted export saved.", "apply":"Shared-kit switch complete.", "cancel":"Uncommitted switch cancelled."}[args.action])


if __name__ == "__main__":
    try:
        main()
    except Refused as error:
        sys.exit(str(error))
    except (OSError, ValueError, KeyError, TypeError, sqlite3.Error, psycopg.Error):
        sys.exit("Migration failed. Check database access and the encrypted bundle. Retry with the same replacement after an interrupted apply.")
