# Move a hosted archive to a 24-word kit

The operator exports ciphertext from the hosted SMS database and the matching pAutofill receiver. The owner converts that export on their own computer. SMS bodies, contact cards, chat details, reactions, attachments, queued reply envelopes and synced authenticators are re-encrypted. Existing IDs, links between records, timestamps and read state are preserved. Independently encrypted OpenPGP messages keep their original encryption.

An active iPhone Actions pairing keeps the account on the original kit. An unclassified phone or an older Android app also prevents conversion. Updated Android phones report their capability at check-in. Local-only authenticators stay on the device that owns them.

### 1. Export one account

Deploy the updated hosted SMS schema, SMS handlers on **all write-serving instances**, and the updated pAutofill receiver before starting. The receiver opens its schema on startup. Run the operator commands on a host with access to the authoritative receiver SQLite file and the SMS PostgreSQL primary. Configure libpq with `PGSERVICE` or its usual environment settings and a password file. Use the existing operator role with write access to the archive and migration tables. The operator script requires Python and psycopg 3.

```sh
python3 hosted/deploy/rekey.py export "$SUBJECT" archive.json --receiver-db "$RECEIVER_DB"
```

Use the same Papamo account UUID in both services. Transfer the encrypted export privately to its owner. Normal use can continue during export. An edit to an encrypted record before apply requires a fresh export.

### 2. Re-encrypt on the owner’s computer

Use the existing 24-word kit if the account already has a hosted pVault password backup. Otherwise generate one with `pvault recovery-kit kit.pdf` and store it offline.

```sh
pvault migrate-kit archive.json --output replacement.json
```

Enter the old kit and the new 24-word phrase at the hidden prompts. The CLI authenticates every original envelope before writing the replacement. Return the replacement privately and confirm its printed SHA-256 receipt with the operator. Retain the replacement until the switch and recovery checks finish.

### 3. Apply and recover

```sh
python3 hosted/deploy/rekey.py apply "$SUBJECT" replacement.json \
  --receiver-db "$RECEIVER_DB" --sha256 "$RECEIPT"
```

The services drain in-flight SMS writes, check that the export is current, and block stale writers. A durable record in each database lets the operator rerun the same apply after an interrupted commit. If apply reports a stale export before the SMS commit, export again and convert the new snapshot. If the SMS commit never happened and you need to abandon a pending switch, use `rekey.py cancel "$SUBJECT" --receiver-db "$RECEIVER_DB"`. After the SMS commit, finish with the original replacement and receipt. Other accounts keep their own keys.

Unlock the web inbox with the new words, re-pair Android, and reconnect pAutofill to the same account with the new kit. Open an older text and attachment, sync an authenticator on a fresh client, and send a new test message. The SMS switch revokes existing phone, computer and autofill archive grants. Older integrations that blindly forward old ciphertext cannot write to a migrated archive. Historical backups and previously exported copies remain encrypted under the key they were written with.

### Run the isolated recovery test

Build `pvault`, the hosted SMS server and the pAutofill hosted receiver in debug mode. With PostgreSQL tools, OpenSSL, Node.js, and the Python packages `psycopg`, `cryptography` and `pexpect`, run the test below as a user who can run `initdb`. Supply the built binary from a pAutofill checkout so the test can exercise its extension code too.

```sh
python3 hosted/deploy/test_rekey.py ../pAutofill/receiver/target/debug/pautofill-receiver
```
