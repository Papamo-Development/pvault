"""Disposable end-to-end cutover with real services, databases and the interactive owner CLI."""
import argparse
import base64
from contextlib import ExitStack
from concurrent.futures import ThreadPoolExecutor
import hashlib
import hmac
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import uuid

import pexpect
import psycopg
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

import rekey

ROOT = Path(__file__).resolve().parents[2]


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def call(port_number, path, token, body=None, method="GET", status=200, headers=None):
    conn = http.client.HTTPConnection("127.0.0.1", port_number, timeout=5)
    try:
        conn.request(method, path, json.dumps(body) if body is not None else None,
                     {"Authorization": "Bearer " + token, "Content-Type": "application/json", **(headers or {})})
        response = conn.getresponse()
        assert response.status == status, (path, response.status, status)
        data = response.read()
        return json.loads(data) if data and response.status == 200 and path != "/healthz" else None
    finally:
        conn.close()


def seal(key, clear):
    nonce = os.urandom(12)
    return base64.b64encode(nonce + AESGCM(key).encrypt(nonce, clear, None)).decode()


def opened(key, value):
    raw = base64.b64decode(value)
    return AESGCM(key).decrypt(raw[:12], raw[12:], None)


def auth_key(device, subject):
    return HKDF(algorithm=hashes.SHA256(), length=32, salt=subject.encode(),
                info=b"papamo/pautofill/authenticator-vault/v1").derive(device.encode())


def services(root, stack, receiver, hosted):
    """Both hosted services over a disposable PostgreSQL cluster and receiver database."""
    db_port, sms_port, auth_port = port(), port(), port()
    env = dict(os.environ, PGUSER="fixture", PGHOST="127.0.0.1", PGPORT=str(db_port), PGDATABASE="postgres")
    def run(args, **kwargs):
        return subprocess.run([str(a) for a in args], env=env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, check=True, **kwargs)
    run(["initdb", "-D", root/"pg", "-A", "trust", "-U", "fixture"])
    run(["pg_ctl", "-D", root/"pg", "-o", f"-h 127.0.0.1 -k {root} -p {db_port}", "-l", root/"pg.log", "-w", "start"])
    stack.callback(run, ["pg_ctl", "-D", root/"pg", "-m", "fast", "-w", "stop"])
    conninfo = f"host=127.0.0.1 port={db_port} dbname=postgres user=fixture"
    pg = stack.enter_context(psycopg.connect(conninfo, autocommit=True))
    pg.execute("CREATE ROLE psms_runtime LOGIN")
    run(["psql", "-Xq", "-v", "ON_ERROR_STOP=1", "-f", ROOT/"hosted/schema.sql"])
    pg.execute("GRANT SELECT, INSERT, UPDATE, DELETE ON accounts,sessions,archived_messages TO psms_runtime")
    pg.execute("GRANT USAGE ON ALL SEQUENCES IN SCHEMA public TO psms_runtime")
    pg.execute("GRANT SELECT ON archive_quota TO psms_runtime")
    key = secrets.token_hex(32)
    (root/"idkey").write_text(key)
    (root/"pgpass").write_text(f"127.0.0.1:{db_port}:postgres:psms_runtime:fixture")
    run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", root/"key",
         "-out", root/"cert", "-days", "1", "-subj", "/CN=localhost"])
    authdb = root/"auth.sqlite"
    def start(argv, options, number, health):
        proc = subprocess.Popen(argv, env={**env, **options}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        def stop():
            proc.terminate()
            proc.wait(timeout=8)
        stack.callback(stop)
        for _ in range(120):
            try:
                if proc.poll() is not None:
                    raise RuntimeError("Fixture service exited.")
                conn = http.client.HTTPConnection("127.0.0.1", number)
                conn.request("GET", health)
                if conn.getresponse().status in (200, 204):
                    conn.close()
                    return
                conn.close()
            except OSError:
                pass
            time.sleep(.05)
        raise RuntimeError("Fixture service did not become ready.")
    start([str(hosted)], {"PSMS_HOSTED_PORT":str(sms_port), "PSMS_HOSTED_PGPASS":str(root/"pgpass"),
                          "PSMS_HOSTED_IDENTITY_KEY":str(root/"idkey")}, sms_port, "/free/v1/readyz")
    start([str(receiver),"serve"], {"PORT":str(auth_port),"SMTP_HOST":"127.0.0.1","SMTP_PORT":str(port()),
          "SMTP_KEY":str(root/"key"),"SMTP_CERT":str(root/"cert"),"PAUTOFILL_MAIL_DOMAIN":"codes.example",
          "PAUTOFILL_DB":str(authdb),"PAUTOFILL_ACCOUNT_KEY":str(root/"idkey")},auth_port,"/healthz")

    def sms(path, token, *args, **kwargs):
        return call(sms_port, "/free/v1/" + path, token, *args, **kwargs)
    def vault(token, *args, **kwargs):
        return call(auth_port, "/v1/authenticator-vault?format=2", token, *args, **kwargs)
    return env, run, pg, key, authdb, auth_port, sms, vault


def run_test(root, stack, receiver, cli, hosted):
    env, run, pg, key, authdb, auth_port, sms, vault = services(root, stack, receiver, hosted)
    subject = str(uuid.uuid4())
    owner = sms("auth/exchange",key,{"subject":subject,"username":"fixture"},"POST")["token"]
    a_session = call(auth_port,"/v1/account/exchange",key,{"subject":subject},"POST")["token"]
    phone = sms("pair",owner,{},"POST")["token"]
    old = "0" * 32
    new = hmac.digest(bytes(32), b"pSMS archive encryption v2", "sha256").hex()
    clear = json.dumps({"sender":"fixture","body":"fixture text"}).encode()
    msg = {"id":str(uuid.uuid4()),"sender":"papamo:encrypted:v1","body":seal(old.encode(),clear)}
    sms("messages",phone,msg,"POST",201,{"User-Agent":"iPhone"})
    items = json.dumps({"version":1,"entries":[{"id":str(uuid.uuid4()),"uri":
        "otpauth://totp/fixture?secret="+base64.b32encode(os.urandom(20)).decode()+"&digits=8&period=45&algorithm=SHA256","sites":[]}]}).encode()
    original = seal(auth_key(old,subject),items)
    vault(a_session, {"revision":0,"items":[original]}, "PUT",204)
    receipts = {}
    def operator(action, filename, success=True):
        result = subprocess.run([sys.executable, ROOT/"hosted/deploy/rekey.py", action, subject,
             root/filename, "--receiver-db",authdb, *(["--sha256", receipts[filename]] if action == "apply" else [])], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        assert (result.returncode == 0) == success, (action, success)
    other_owner = sms("auth/exchange",key,{"subject":str(uuid.uuid4()),"username":"another"},"POST")["token"]
    iphone = sms("pair",other_owner,{},"POST")["token"]
    operator("export","old",False)
    sms("messages",phone,{**msg,"id":str(uuid.uuid4())},"POST",201,{"User-Agent":"iPhone"})
    sms("pair",phone,method="DELETE",status=204)
    phone = sms("pair",owner,{},"POST")["token"]
    sms("checkin",phone,{},"POST",204,{"User-Agent":"pSMS-Android","x-psms-recovery-version":"2"})
    aid = pg.execute("SELECT id FROM accounts WHERE sg_subject=%s",(subject,)).fetchone()[0]
    # A claim admitted before a rotation must recheck the token after getting
    # the write lock, even when rotation revoked the token while it waited.
    with ThreadPoolExecutor(max_workers=1) as threads:
        with pg.transaction():
            pg.execute("SELECT pg_advisory_xact_lock(%s::bigint # 726195442::bigint)", (aid,))
            claim = threads.submit(sms,"outbox/claim",phone,{},"POST",401)
            deadline = time.monotonic() + 5
            while not pg.execute("SELECT EXISTS(SELECT FROM pg_locks WHERE locktype='advisory' AND NOT granted)").fetchone()[0]:
                assert time.monotonic() < deadline, "Claim did not wait on the switch."
                time.sleep(.01)
            pg.execute("DELETE FROM sessions WHERE digest=%s", (hashlib.sha256(phone.encode()).digest(),))
        claim.result()
    phone = sms("pair",owner,{},"POST")["token"]
    sms("checkin",phone,{},"POST",204,{"User-Agent":"pSMS-Android","x-psms-recovery-version":"2"})
    blob = seal(old.encode(), bytes(range(256)))
    pg.execute("INSERT INTO message_attachments VALUES (%s,%s,0,%s,now())",(aid,msg["id"],blob))
    card = "a"*64
    pg.execute("INSERT INTO contact_cards(account_id,contact_id,phone_card,manual_card) VALUES(%s,%s,%s,%s)",(aid,card,blob,blob))
    pg.execute("INSERT INTO chats(account_id,id,envelope) VALUES(%s,%s,%s)",(aid,"b"*32,blob))
    pg.execute("INSERT INTO message_reactions(account_id,id,message_id,envelope) VALUES(%s,%s,%s,%s)",(aid,str(uuid.uuid4()),msg["id"],blob))
    pg.execute("INSERT INTO outbox(account_id,id,envelope) VALUES(%s,%s,%s)",(aid,str(uuid.uuid4()),blob))
    operator("export","old")
    def convert(filename, output, correct=True):
        child = pexpect.spawn(str(cli), ["migrate-kit",str(root/filename),"--output",str(root/output)],encoding="utf8",timeout=10)
        for prompt, secret in [("Original SMS kit", "abandon "*11+"about" if correct else secrets.token_hex(16)),
                              ("New 24-word recovery phrase","abandon "*23+"art"),("Enter it again","abandon "*23+"art")]:
            child.expect_exact(prompt)
            child.sendline(secret)
        if correct:
            child.expect(r"SHA-256 ([a-f0-9]{64})")
            receipts[output] = child.match.group(1)
        child.expect(pexpect.EOF)
        child.close()
        assert (child.exitstatus == 0) == correct
    convert("old","wrong",False)
    assert not (root/"wrong").exists()
    convert("old","new")
    good_receipt = receipts["new"]
    receipts["new"] = "0" * 64
    operator("apply", "new", False)
    receipts["new"] = good_receipt
    # A legitimate edit after export makes the batch stale.
    pg.execute("UPDATE outbox SET envelope=%s WHERE account_id=%s",(seal(old.encode(),b"new"),aid))
    operator("apply","new",False)
    operator("export","current")
    convert("current","replacement")
    auth = sqlite3.connect(authdb)
    stack.callback(auth.close)
    # Inject a storage failure at the receiver commit boundary.
    auth.execute("CREATE TRIGGER test_stop BEFORE UPDATE ON authenticator_vaults BEGIN SELECT RAISE(ABORT,'fixture'); END")
    auth.commit()
    operator("apply","replacement",False)
    operator("cancel","replacement",False)
    sms_writer = hashlib.sha256(("pVault/sms-writer/v2:"+new).encode()).hexdigest()
    auth_writer = hashlib.sha256(("pVault/authenticator-writer/v2:"+new).encode()).hexdigest()
    sms("archive", owner, method="DELETE", status=423, headers={"x-pvault-reset":"2"})
    for headers in [{},{"x-pvault-writer":sms_writer}]:
        sms("messages",owner,msg,"POST",423,headers)
    vault(a_session,{"revision":1,"items":[]},"PUT",423,{"x-pvault-writer":auth_writer})
    auth.execute("DROP TRIGGER test_stop")
    auth.commit()
    operator("apply","replacement")
    operator("apply","replacement")
    sms("messages",iphone,msg,"POST",201,{"User-Agent":"iPhone"})
    sms("messages", other_owner, msg, "POST", 401, {"x-psms-inbox":str(aid), "x-pvault-writer":sms_writer})
    sms("messages",owner,msg,"POST",412)
    sms("outbox/claim",owner,{},"POST",412)
    sms("contacts/"+card+"/card",owner,{"envelope":blob},"PUT",412,{"x-psms-inbox":"99999"})
    vault(a_session,{"revision":2,"items":[]},"PUT",412)
    sms("messages",phone,msg,"POST",401)
    for row in sms("messages",owner)["messages"]:
        assert opened(bytes.fromhex(new),row["body"]) == clear
    for table, keys, col in rekey.FIELDS[1:]:
        for value, in pg.execute(f"SELECT {col} FROM {table} WHERE account_id=%s",(aid,)):
            assert opened(bytes.fromhex(new),value) == (b"new" if table == "outbox" else bytes(range(256)))
    result = vault(a_session)
    assert result["revision"] == 2 and opened(auth_key(new,subject),result["items"][0]) == items
    run(["node",ROOT/"hosted/deploy/check_recovered_authenticator.mjs",receiver.parents[3]],
        input=json.dumps({"subject":subject,"original":original,"restored":result["items"][0]}).encode())
    vault(a_session,{"revision":2,"items":result["items"]},"PUT",204,{"x-pvault-writer":auth_writer})
    current_phone = sms("pair/shared-kit",owner,{},"POST",headers={"x-pvault-writer":sms_writer})["token"]
    sms("messages",current_phone,{**msg,"id":str(uuid.uuid4()),"body":seal(bytes.fromhex(new),clear)},"POST",201,{"x-pvault-writer":sms_writer})
    sms("archive", owner, method="DELETE", status=412)
    sms("archive", owner, method="DELETE", status=204, headers={"x-pvault-reset":"2"})
    assert not sms("messages",owner)["messages"]
    # An older, single-blob authenticator vault uses the same rotation and
    # remains readable to a format=2 client after the switch.
    legacy_subject = str(uuid.uuid4())
    sms("auth/exchange",key,{"subject":legacy_subject,"username":"legacy"},"POST")
    legacy_session = call(auth_port,"/v1/account/exchange",key,{"subject":legacy_subject,"plus":True},"POST")["token"]
    legacy_cipher = seal(auth_key(old, legacy_subject), items)
    call(auth_port,"/v1/authenticator-vault",legacy_session,{"revision":0,"ciphertext":legacy_cipher},"PUT",204)
    subject = legacy_subject
    operator("export", "legacy")
    convert("legacy","legacy-replacement")
    operator("apply","legacy-replacement")
    assert opened(auth_key(new,subject),vault(legacy_session)["ciphertext"]) == items
    print("iPhone enrollment, stale export, interrupted cutover, retry, old-writer rejection and new-kit recovery passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receiver", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp, ExitStack() as cleanup:
        run_test(Path(tmp),cleanup,args.receiver.resolve(),ROOT/"target/debug/pvault",ROOT/"hosted/target/debug/psms-hosted")
