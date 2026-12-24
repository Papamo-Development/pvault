# pSMS handoff

pSMS is the texts app; pVault is the umbrella product name. See [Naming: pSMS and pVault](#naming-psms-and-pvault) for the names that deliberately stay pvault or psms.

Hosted Plus billing is linked from the Papamo web inbox account menu. Personal archive owners open Polar checkout or the customer portal through the hosted API. The desktop, CLI, and MCP self-hosted archives remain free and have no local billing command. To activate hosted billing, configure PSMS_POLAR_TOKEN, PSMS_POLAR_PRODUCT and PSMS_POLAR_WEBHOOK_SECRET on the hosted service, apply hosted/schema.sql, deploy the web and hosted changes, and enable the customer.state_changed webhook before opening Plus sign-ups in the plan editor. The webhook uses the standard whsec_ signing format.

## pVault password manager

The desktop app edits local KDBX databases and Papamo’s encrypted password vault. The desktop holds the unlocked keys. Entry editing, the generator, custom fields, attachments, groups, history, recycle bin, search, key files, local merging and password changes stay on the desktop. The CLI has the separate `pvault copy-authenticator` workflow. The hosted inbox, archive HTTP API and MCP do not receive decrypted password records or local file credentials. Adding those surfaces needs a client-side unlock and consent flow.

Local saves keep the previous ciphertext in a sibling `.pvault.bak` file. Changing a local password replaces the rolling backup with the verified new ciphertext. Other copies remain under their original keys. New attachment imports accept up to 10 MiB each. Existing larger attachments remain readable. The hosted server stores the complete encrypted snapshot as PostgreSQL `bytea` with a 32 MiB envelope limit, including attachments and history. Exporting an attachment writes a plaintext file at a user-selected new path.

Set `PVAULT_TEST_KEEPASSXC_CLI` to an independent KeePassXC CLI executable before running `cargo test --locked` to exercise interoperability. Covered formats are KDBX 3.1, 4.0 and 4.1. Future minor versions, all upstream UI and integration workflows, and lossless handling of every third-party extension remain unverified. Do not advertise full compatibility.

## Start and verify

1. Put the matching `psms` and `psms-desktop` executables in one directory. Run `psms init`. On Windows, find **pSMS** in the notification area, including its overflow menu.
2. Run `psms status` to see the selected local HTTP address. Right-click the tray icon and choose **Open** for the native GPUI Kit dashboard. **Settings** opens the inbox preferences. Close the window to leave ingestion running. **Exit** shuts down the daemon. On other platforms use `psms desktop`, `psms settings`, and `psms stop`.
3. Choose a reachable HTTPS origin. Forward an existing HTTPS reverse proxy to the reported local address, start a named Cloudflare tunnel, or run `psms tunnel quick` in a second terminal with cloudflared installed. A temporary URL changes when the connector restarts. For another provider point its outbound connector at the same HTTP origin. Verify that it passes the Authorization header and POST body. CGNAT permits this outbound setup.
4. Run `psms onboard --endpoint https://YOUR-HOST/v1/messages --output PRIVATE-NEW-FOLDER`. Keep the recovery key on a trusted device. Sign the private shortcut on macOS and import it on the phone. This step still requires Apple signing before distribution. For a second phone or an OpenPGP shortcut, match the encrypted wire format in README. The native viewer decrypts an Actions message with that message's archive key.
5. On an unlocked test phone, receive “pSMS test one”. Refresh the dashboard, enter the recovery key and select the conversation. Repeat while locked, checking for a second row before unlocking. Mac-to-iPhone library sync was observed by the owner. Background delivery, signed distribution and actual iPGMail output need device testing.
6. Verify the open/close/exit menu experience manually on the Windows desktop. Verify Linux and Apple Silicon macOS from CI artifacts. No public infrastructure or cloud account is provisioned by this checkout. The background process runs for the current session; boot-time service installation is future work.

## Mac capture handoff — iPhone and iPad

The first simulator frames show the live hosted sign-in screen in Safari. [iPhone portrait](docs/screenshots/mobile/iPhone-sign-in.png) · [iPad portrait](docs/screenshots/mobile/iPad-sign-in.png).

The Mac is the publisher’s capture workstation. The reader follows Safari, Files and Shortcuts on their own mobile device. Capture one full set on iPhone and another on iPad. Use a disposable account and synthetic messages throughout.

### Hosted pairing with the shared pSMS shortcut

Hosted accounts all use one shared, signed shortcut named **pSMS**: https://www.icloud.com/shortcuts/e0046fb5e18a44b892068c95f92a0d67. It holds no credentials; its single import question receives each person's private setup. In **Connect a phone**, a computer shows a QR code that opens `papamo.dev/sms/pair` on the iPhone, with the setup in the link fragment. On an iPhone, the dialog shows the same buttons directly. The phone page copies the setup and opens the iCloud link, and the user pastes the setup and taps **Add Shortcut**. Step 4 of the dialog confirms the first run and the first real text. The iPhone frames are in the Papamo site under `public/images/psms/pair-phone-*.png`, and the Mac frames under `mac-*.png`, all marked with red boxes and arrows.

To republish the shortcut after changing `examples/pSMS-Capture.shortcut`: copy it to a file named `pSMS.shortcut`, run `shortcuts sign --mode anyone`, open the signed file on a Mac, answer the setup question with the placeholder `PSMS_SETUP`, choose **Replace** for the existing template named pSMS (macOS keeps the old copy as **pSMS 1**; delete it afterwards), then use Share → Copy iCloud Link in its editor. Check the link with `https://www.icloud.com/shortcuts/api/records/<id>` (download the `shortcut` field and confirm the import question and fixes), then update `app/sms/pair/route.ts` and this file. The shortcut carries its own Message automation ("When I Get a Message Containing ' '"); on macOS it appears under Automation in the Shortcuts sidebar with an on/off switch. Turn it on for one device only, or each text is uploaded twice.

Only a change to the shortcut needs a Mac. Regenerate `examples/pSMS-Capture.shortcut`, sign it as `pSMS.shortcut`, import it on the Mac and use **Share → Copy iCloud Link**. Replace the link in the site's `app/sms/pair/route.ts` and `app/sms/inbox/shell.ts`. Phones keep the copy they installed until their owner pairs again.

### First run of a self-signed shortcut (self-hosted)

Self-hosted operators still create a personal shortcut with `psms onboard` or the desktop app and sign it on a Mac. The frames below show that flow.


Adding the shortcut is not the last step. Open it once by hand so the system asks for its permissions. Approve **Always Allow** at the network prompt, otherwise background message runs stop at it. A run without an incoming message uploads one **pSMS setup** check message instead of a text. It confirms the upload credential and archive key end to end. Shortcuts built before this change uploaded an empty message instead. The inbox, desktop and MCP show those rows as the same setup check.

| Step | Mac | iPhone | iPad |
| --- | --- | --- | --- |
| Open the downloaded file | Double-click `pSMS_Ready.shortcut` in Finder. | [Files → Downloads](docs/screenshots/setup/iphone/01-files.png) | [Files → Downloads](docs/screenshots/setup/ipad/01-files.png) |
| Add it | [Add Shortcut](docs/screenshots/setup/mac/01-add-shortcut.png) | [Add Shortcut](docs/screenshots/setup/iphone/02-add-shortcut.png) | [Add Shortcut](docs/screenshots/setup/ipad/02-add-shortcut.png) |
| Run it once | [Double-click the tile](docs/screenshots/setup/mac/02-library.png), then [press ▶](docs/screenshots/setup/mac/03-open-and-run.png) | [Tap the tile](docs/screenshots/setup/iphone/03-library.png) | [Tap the tile](docs/screenshots/setup/ipad/03-library.png) |
| Allow the Actions app | [Allow](docs/screenshots/setup/mac/04-allow-actions.png) | Allow (physical device only) | Allow (physical device only) |
| Allow the upload | [Always Allow](docs/screenshots/setup/mac/05-allow-network.png) | [Allow](docs/screenshots/setup/iphone/04-allow-connect.png) | [Allow](docs/screenshots/setup/ipad/04-allow-connect.png) |
| Check the inbox | A **pSMS setup** conversation appears. | Same | Same |

Captured on 27 Nov 2026. The Mac frames come from macOS Shortcuts with the Actions app installed. The iPhone 17 Pro and iPad Pro 11-inch (M5) frames come from iOS 26.2 simulators. All runs used the current template with a dummy upload credential and demo key, and the prompts were declined or rejected, so nothing was stored. Simulators cannot install the Actions app. Their capture copy therefore replaced **Encrypt** with **Base64 Encode**. On a physical iPhone or iPad, also expect the “run actions from Actions” prompt shown in the Mac frames. The demo shortcut is named `pSMS_Setup`; the file downloaded from the inbox is named `pSMS_Ready`.

### Launch the walkthrough

From a Mac checkout, install an iOS simulator runtime in Xcode, then run one of these commands:

```sh
bash scripts/mac-onboarding.sh iphone
bash scripts/mac-onboarding.sh ipad
```

The launcher signs the credential-free **pSMS Capture** template, opens it in Mac Shortcuts, boots an available simulator of the requested family and opens the hosted inbox in Safari. It prints the device-specific screenshot command. To pick a runtime explicitly, pass its UDID as the second argument after listing devices with `xcrun simctl list devices available`. Use `mac` for the Shortcuts import alone or `sign-only` for a signed distribution file. macOS or Apple may ask for approval. Enable the import on screen. For Safari-only captures without iCloud, prefix the command with `PSMS_SIMULATOR_WEB_ONLY=1`. On iPad, use Simulator’s Rotate Left/Right control for the landscape pass. The workflow captures the public Safari screen on both device families independently of signing. Inspect each capture before publishing it.

### Publish the reusable shortcut once

Open the signed **pSMS Capture** on the Mac. Inspect the single setup import question and confirm the default is empty or `{}`. Use the untouched template to create an iCloud sharing link, or distribute the public signed file from a trusted HTTPS page. Validate the published link in Safari on a device with a different Apple account. Paste private setup only into a recipient’s own copy after import. Personal setup includes an upload credential and encryption key. Keep personalized shortcuts and pSMS.json private. The hosted link was first published from this template on 27 Nov 2026 with the contact-card steps: when an upload answers `contact_card: wanted`, the shortcut reads the sender's name, company, job title, phone numbers, emails and photo from Contacts, seals them with the archive key and sends them with `PUT /contacts/{id}/card`. The first card prompts for Contacts access on the iPhone. The card steps only run for a sender saved in Contacts: the shortcut takes the sender's name, looks it up with **Find Contacts** (limit 1) and reads the details from the contact it found. Reading details straight from the sender stopped the whole run with “couldn't convert from Text to Contact” for senders that are plain text, such as the alphanumeric sender of a verification code. The message itself was already uploaded by then, so only the error alert was visible. The hosted link above was republished with this fix on 28 Nov 2026, replacing `f1632cbef29643d19b9bb7ba28daa6aa`; phones keep their installed copy until their owner pairs again. Apple documents [sharing a shortcut](https://support.apple.com/guide/shortcuts/apdf01f8c054/ios) and [import questions](https://support.apple.com/guide/shortcuts/apdf330fd3a0/ios).

### Phone-only steps to photograph

| File | User action and frame |
| --- | --- |
| 01-sign-in | Open papamo.dev/sms/inbox in Safari. Sign in with the demo account. |
| 02-first-run | Show the empty inbox and tap **Set up my iPhone** or **Connect a phone**. |
| 03-backup | Create pairing files. Save **pVault-Recovery-Kit.pdf** to Files or write the numbered words on paper. Show the download button or a clearly marked public sample. |
| 04-private-setup | Use **Copy private phone setup** in the pairing panel. Self-hosted users can copy the contents of their private pSMS.json from their operator. Keep the clipboard contents off camera. |
| 05-install | Install Actions on the receiving device. Open the public pSMS Capture link in mobile Safari, start import, paste setup into the single import question and finish adding the shortcut. Capture the question while it is empty. |
| 06-trigger | On the receiving iPhone open Shortcuts → Automation. Enable the imported Message trigger if present. Otherwise create a personal Message automation, select a test sender or supported filter, and pass the incoming Message to **Run Shortcut → pSMS Capture**. |
| 07-enable | Select **Run Immediately** where available. Capture the actual enabled state and any first-run network permission for the test archive. |
| 08-delivery | Receive an ordinary SMS containing “pSMS test one” on a physical iPhone. Verify the synthetic sender and timestamp in the browser inbox. Repeat with the receiving iPhone locked and check from a second signed-in device before unlocking. |
| 09-restore | In a fresh test browser profile, sign in and show the empty recovery field. Enter the 12 demo words privately, then capture the restored synthetic conversation. |

On **iPad**, cover portrait and landscape Safari, Files download, account menu, recovery and reading a conversation from the paired iPhone. Capture Split View if available. If demonstrating Messages forwarded from an iPhone, record the exact device settings and separately verify whether its personal automation fires. Claim iPad capture only for a configuration tested end to end. Apple describes [forwarding iPhone texts to other devices](https://support.apple.com/en-us/102545).

Store captures under `ios-<version>/iphone/`, `ipados-<version>/portrait/` and `ipados-<version>/landscape/`. Record device, runtime, Actions version, locale, and simulator versus hardware. Capture simulator frames with `xcrun simctl io <UDID> screenshot <file>.png`. Check Shortcuts, Actions and trigger availability in each runtime; capture missing steps on physical hardware. Use a real incoming SMS for delivery evidence. Simulator APNs injection tests a different trigger. Keep recovery phrases, account passwords, raw phone configuration, real messages, and private share links out of published screenshots.


## Feature parity

AGENTS.md asks every surface to match. Web is the hosted inbox at papamo.dev/sms/inbox; Desktop is the GPUI app on a self-hosted archive; CLI and MCP are `psms` subcommands. "—" marks a feature that does not apply there. Close the remaining gaps or explain them here.

| Feature | Web | Desktop | CLI | MCP |
| --- | --- | --- | --- | --- |
| Read conversations | Yes | Yes | `manage inbox` | search and get tools |
| One person however their number is written (`+63 992 037 1891`, `+639920371891`, `09920371891`: same last ten digits) | One conversation; contact card found by number (`phoneKey`) | One conversation; card found by number (`archive::phone_key`, `settle_contacts`) | `manage inbox list` search matches the number in any spelling (`cards::phone_key`) | `search_messages` sender filter and the contact on each message match by number; `contact_history` by sender still uses the exact spelling, since each spelling has its own contact ID |
| Report a recovery key made for another archive | Error on the unlock form; stays locked | Notice in the unlock box | `manage inbox list` and `show` fail with an error | search and history tools return an error |
| Unlock with the 12 words or key | Yes | Yes | key file | key at launch |
| Unlock with the recovery kit PDF | Yes | Yes | `--key-file` takes the PDF | `--key-file` takes the PDF |
| Star messages | Yes: click a bubble or ☆, filter ★ | Yes | `manage inbox` | `update_message`, star filter |
| Read and unread status | Yes (hosted) | Yes (SQLite storage) | `inbox read`, `unread`, `list --unread` | `update_message`, `read` field and `unread` filter |
| New messages without refreshing | pushed | polls the local file | — | — |
| Contact names and photos | Yes | Yes (SQLite storage) | `contact list`, `show` (photo reported, not shown) | contact cards on messages and contacts |
| Edit contacts | Yes, with photo | Yes, with photo | `contact set`, `reset` (no photo) | `set_contact`, `reset_contact` (no photo) |
| Labelled phone numbers and emails | Yes | Yes | `--phone label=value` | Yes |
| Connect a phone | QR and setup page | self-hosted setup | `onboard` | — |
| Recovery kit again | Settings | Settings | `onboard` writes a fresh kit | — |
| Appearance | Settings | Settings | `manage theme` | — |
| Browser autofill | Settings | Access tokens | `manage access` | — |
| Connected inboxes for email codes | Setup step and Settings → Email codes: one connector address per email address, kept by autofill.papamo.dev | Gap: connect them in the web inbox or the pAutofill extension, which handle Gmail's confirmation | Gap | Gap |
| pAutofill authenticator vault | — (Papamo accounts use autofill.papamo.dev) | — (nothing to show: ciphertext only) | — | — |
| pAutofill desktop app reads one-time codes | Signs in through papamo.dev and gets a year-long `autofill` session; listed in Settings as **pAutofill** with Revoke | Self-hosted: the browser token from Access tokens, made to last a year | `manage access create browser --days 365` | — (the app is the client) |
| Scoped tokens, webhooks, sync timing | — (hosted has none) | Settings | `manage` | — |
| Connected phones list | Settings | — (one upload token) | `manage access` | — |
| Hosted archive | Yes | Yes: setup's "Use my papamo.dev inbox" or Settings → Reply from anywhere; reads, stars, read status, cards and replies through the relay's computer token, refetching when the outbox claim reports a newer message | Gap | Gap |
| Reply from a conversation | Yes: sealed in the browser, queued for pSMS for Mac | Yes on Mac, through Messages | `outbox send` | `send_message` |
| Reply from anywhere (Mac at home sends) | Queues; shows waiting, sending, failed | Settings → Reply from anywhere: papamo.dev or any self-hosted URL | `outbox send`, `status` (local archive) | `send_message`, `outbox_status` |
| Connect a self-hosted archive to papamo.dev (Plus) | Reads and replies to the synced copy | Settings → papamo.dev Plus (connect, restore, disconnect) | `manage cloud connect/status/restore/disconnect` | `cloud_status` |
| Team inboxes (Plus) | Settings → Team inboxes; open a shared inbox | Gap: desktop opens self-hosted archives only | Gap | Gap |
| Managed webhooks (Plus) | Settings → Webhooks, delivery log, retry | Gap: self-hosted keeps its own webhooks in Settings | Gap | Gap |
| One-time code alerts | Browser extension (autofill) | Native notification with Copy code / Type code; Tab types the code for a minute (macOS; Windows and Linux show a plain notification and copy the code) | — | — |
| Devices-only send API (LAN, Tailscale) | — (hosted) | Settings → Your devices, send key | `manage devices`, `access create send` | — (configuration) |
| Notification for each new text | Settings → Notifications: while the tab is open and unlocked, even in the background (browser notifications, no push service yet) | Settings → Notifications (on by default); codes keep their own Copy/Type alert | — (no long-running UI) | — |
| Start a new conversation | ✎ beside the star filter: To field, then the usual composer; queued for pSMS for Mac | + beside Messages (pSMS for Mac only, since Messages sends it) | `outbox send` to any number | `send_message` to any number |
| Open at login, installing updates on start | — | Settings → Open at login, off until turned on (LaunchAgent, Windows Run key, XDG autostart); a login launch installs a waiting update straight away | — | — |
| Photos, files and group chats | Yes: group threads with each sender, photos opened in the browser, files to save | Yes, and sends photos and files through Messages | `inbox chats`, `inbox list --chat`, `inbox save` | `list_chats`, `save_attachment`, `search_messages` chat filter |
| Tapbacks and threaded replies | Yes (shown) | Yes (shown) | In `inbox list` | In message results |
| Reply in a group chat | Yes: queued to the group's Messages chat | Yes | `outbox send <send_to>` | `send_message` to `send_to` |
| Send later | 🕘 beside Send | Later beside Send | `outbox send --at +2h` | `send_message` `send_at`/`delay_minutes` |
| Names and photos from the computer's address book | — (browsers can't read it) | macOS: Settings → Mac Contacts sends a sealed card (`"copy":"device"`, stored as the phone copy) for each sender it matches; Windows and Linux have no address book API to read yet | Gap: reads cards, can't read Mac Contacts | Gap: reads cards only |
| Switch between papamo.dev and this computer's archive | Hosted only | Settings → Where your texts live, with a confirmation that explains the switch, plus Sync to web (Plus) | `manage cloud connect` | — |

## BlueBubbles parity

pSMS aims to be BlueBubbles with end-to-end encryption, self-hosting and an iPhone Shortcut route for people without a Mac. BlueBubbles' server (Apache-2.0) reads `~/Library/Messages/chat.db` and sends through Messages with AppleScript; a separate Private API helper needs System Integrity Protection turned off. pSMS for Mac does the first part the same way (`desktop-ui/src/mac_messages.rs`, Settings → Messages on this Mac, Full Disk Access) and stores everything sealed: the server sees opaque chat IDs and envelopes only.

| BlueBubbles feature | pSMS | Notes |
| --- | --- | --- |
| Receive iMessage and SMS, both directions | Yes (Everything mode) | Polls new chat.db rows; Photos & groups mode keeps the Shortcut for plain texts and replaces its copy when both arrive |
| Text stored in `attributedBody` | Yes | Same NSString/typedstream approach as BlueBubbles' parser |
| Attachments | Yes | Sealed per message (`/messages/{id}/attachments/{n}`), HEIC converted to JPEG, 1.5 MB per file, 100 MB per papamo.dev account |
| Group chats and members | Yes | `/chats` holds sealed title, members and the Messages chat identifier |
| Tapbacks (receive) | Yes | Sealed `/messages/{id}/reactions/{id}`; removing one deletes it; they don't count as texts |
| Threaded replies (receive) | Yes | `reply_to` inside the sealed record |
| Send text, send attachments, send to groups | Yes on the Mac; text to groups from every surface | AppleScript `chat id` and `POSIX file`, as BlueBubbles does without its helper. Gap: sending a file from web, CLI or MCP needs an upload path to the Mac |
| Scheduled messages | Yes | Outbox `send_at` on both servers |
| Contacts | Yes | Phone cards, Mac Contacts and edits |
| Webhooks, REST API, push | Yes | Webhooks, `/messages`, SSE and papamo.dev events |
| Search, statistics | Search yes; statistics gap | — |
| Edits and unsends (receive) | Yes | A date-based pass like BlueBubbles' seals one replaceable change event per message (stored with reactions); clients show the latest text with Edited, or This message was unsent |
| Delivered/read receipts for sent texts | Gap | Same reason as edits |
| Group renames, participant changes as events | Gap | Rows with `item_type` 1–3 are skipped today |
| Send tapbacks, typing indicators, edit, unsend, mark read on the Mac, rename groups, add or remove people, effects, mentions, Focus status | Not planned for now | All need BlueBubbles' Private API, which needs SIP disabled. That weakens a core macOS protection, which conflicts with pSMS's privacy promise; revisit only as an explicit, warned opt-in |
| Find My, FaceTime | Not planned | Out of scope for a message archive |

Run `cargo test --offline -- --ignored copies_messages_into_a_running_archive` in `desktop-ui` with `PSMS_MESSAGES_TEST="<api url> <owner token>"` against a running local service to exercise the whole copy path with a synthetic chat.db.

## Product scope

Each recipient has a separate encrypted archive. Bundled SQLite is the default. Settings and first-run onboarding also support PostgreSQL, MySQL, MariaDB and SQL Server. The original SQLite file stays available for backup after migration. Verify the active destination with `psms storage status`.

The desktop groups incoming messages into conversations and supports dark mode. On a Mac it replies through the Messages app with AppleScript, using Text Message Forwarding for SMS when the iPhone allows it, and saves each sent reply sealed in the archive through `POST /v1/messages`.

### Plans

Hosted accounts have a plan (`accounts.plan` → `plans`): Free, Plus and Enterprise. Self-hosted pSMS has no plans or limits.

- Free: the latest 100 messages (a new message deletes the oldest unstarred one; an all-starred full archive refuses with 507), 3 phones, replies, autofill, contact cards, and 100 API calls per 30 minutes. Plus and Enterprise are unlimited and include webhooks; both are not yet open for sign-up (no billing yet), and the pricing page offers a waitlist or contact link.
- `archive_quota` gives each account's effective limits and gates; admins (`admin_role_snapshot`) are unlimited. Gates: `max_phones` on `/pair`, `replies` on `/computers` and `/outbox`, `autofill` on `/auth/browser` and on `/computers` for pAutofill, all answering 402. `webhooks` is reported for hosted webhooks when they are built.
- API throttle (`throttle` in `hosted/src/main.rs`): counts requests made with computer tokens per account in 30-minute windows, with `x-ratelimit-*` headers and 429 plus `Retry-After`. The signed-in inbox, phone uploads and the Mac relay's claim and result calls are not counted.
- `GET /free/v1/plans` is public and cached (five minutes in memory and `Cache-Control: public, max-age=300`); papamo.dev/sms renders it with five-minute revalidation. Admins edit plans in the inbox (Account → Edit plans), through `GET/PUT /free/v1/admin/plans[/{id}]`; saving clears the server cache and revalidates /sms. The runtime role can update only the editable plan columns.
- Admins move accounts between plans by hand in the same dialog (search by name or account number), through `GET /free/v1/admin/accounts?q=` and `PUT /free/v1/admin/accounts/{id}/plan`. There is no billing yet, so this is how paid plans are granted.

### Plus for self-hosters and teams

Plus (plan id `plus`, 5,000 messages) and Enterprise (everything in Plus, capacity set per account by admins, plus support) unlock:

- Connect a self-hosted archive (`src/cloud.rs`, hosted `src/sync.rs`). The local service links with a papamo.dev computer token (`PUT /v1/cloud`), then pushes messages not yet synced (`POST /free/v1/sync/push`, original times kept) and pulls new ones with a microsecond cursor (`GET /free/v1/sync/pull`). Phones can therefore send to papamo.dev with no tunnel; pulled messages fire local webhooks through the usual triggers. Contact cards sync both ways by timestamp; computer tokens write the edited copy. `POST /v1/cloud/restore` resets the cursor to pull everything onto a new computer. Stars and read status do not sync yet. External SQL storage is not supported.
- Team inboxes (hosted `src/teams.rs`): owners add members by account number; members send `x-psms-inbox: <owner id>` (the site proxy adds it from the inbox picked in Settings) and unlock with the owner's recovery words. Saved keys are kept per inbox in the browser.
- Managed webhooks (hosted `src/webhooks.rs`): up to 10 HTTPS destinations; a database trigger queues `message.created` deliveries for plans with webhooks; every region's worker claims due deliveries with `SKIP LOCKED`, pins DNS to a public address (private, loopback, link-local, CGNAT and metadata addresses are refused), sends `{delivery_id, event, message_id}` with the destination's secret as a bearer token, and retries with backoff for 10 attempts. `GET /webhooks/deliveries` is the log; `POST …/{id}/replay` retries.
- Reply from anywhere already works for any account: queued texts wait on papamo.dev until the Mac is back, and pSMS opens at login.

### papamo.dev inbox on the desktop

Desktop setup no longer makes its own hosted shortcut or key. "Use my papamo.dev inbox" checks `GET /phones`; with no phone it opens `papamo.dev/sms/inbox#connect`, which starts the web QR pairing with the account's key. It then gets a computer token and asks for the recovery words; `Relay::check` verifies them against the inbox and `relay::save` keeps the token and key in the Keychain. Whenever the relay points at papamo.dev, the desktop shows that inbox instead of the local archive, unlocked with the Keychain key (`desktop-ui/src/relay.rs` `page`, `star`, `mark_read`, `save_card`, `store_sent`). It refetches a page only when `newest` from the relay's outbox claim grows or the page or filter changes, so viewing barely uses the free plan's API calls.

### One-time codes on the desktop

`desktop-ui/src/otp.rs` finds 4–8 digit codes in texts that mention a code (or the `@site #code` autofill format) and skips amounts, times and phone numbers. New local messages are checked while the archive is unlocked; the relay checks papamo.dev or remote inboxes using `newest` from `POST /outbox/claim`, fetching `GET /messages?limit=5` only when it grows. On macOS the app (as pSMS.app) posts a UserNotifications banner with **Type code** and **Copy code**; development builds without a bundle fall back to an osascript banner. With Accessibility permission, a CGEvent tap swallows a plain Tab and types the code while it is under a minute old. Codes live only in memory. Settings → One-time codes turns this off and asks for Accessibility.

### pAutofill desktop app

The pAutofill desktop app (in the pAutofill repository) signs in on its own through `papamo.dev/login#pautofill-desktop=…`, the same encrypted loopback hand-off pSMS for Mac uses. The site exchanges an owner token and calls `POST /free/v1/computers` with `{"client":"pAutofill"}`. That issues a session with the `autofill` scope for a year and answers `{"token","expires_at"}` (`expires_at` is Unix seconds, now returned for every computer token). Only the owner's own sign-in may ask, never another token or a team inbox (`x-psms-inbox` is refused with 403), and the plan's `autofill` gate applies. An account keeps its 10 newest pAutofill sessions.

The `autofill` scope reads `GET /otp/recent` and `GET /otp/events`, as a browser token does, and can sign itself out with `DELETE /auth/session`. `identity` refuses it, so it cannot read the inbox, send, pair, change contacts or do anything else an owner or computer token can. `/phones` lists it as `kind: "computer"` with `client: "pAutofill"`, so the web inbox, pSMS for Mac and older clients show it among API keys and computers; `DELETE /phones/{id}` revokes it, and erasing the archive removes it. It is not rate-limited. Apply `hosted/schema.sql` before deploying: it widens `sessions_scope_check` to allow `autofill`.

Parity: self-hosted archives have no papamo.dev sign-in. The pAutofill app uses a self-hosted server, browser token and key there, as the extension does, so the desktop app, CLI and MCP need no new feature.

### Releasing

GitHub Actions builds nothing on pushes to main; check locally first (AGENTS.md). To release, raise the version in `Cargo.toml` and `desktop-ui/Cargo.toml`, commit, and run from a clean `main`:

- **On the Mac:** `scripts/release.sh`. It runs every check and test, builds macOS with the disk image and, with Docker running (`colima start --vm-type vz --vz-rosetta`), both Linux architectures through `scripts/build-linux.sh` (Ubuntu 24.04 image in `packaging/linux/build.Dockerfile`, same steps as CI). Actions then builds only Windows.
- **On Windows:** `scripts/release.ps1`. It builds Windows with the NSIS installer (and Linux, given Docker and Git Bash). Actions then builds only macOS.

Both upload `local-papamo-sms-<target>.tar.gz` bundles to a draft release and start `build.yml` with `tag` and `skip`. Its `plan` job drops the skipped targets, the `release` job unpacks the bundles next to the Actions artifacts, signs everything with the key that exists only in Actions, publishes, and `rollout` updates the servers. A manual run of `build.yml` with a tag and no `skip` builds everything on Actions. Server-only changes still go out with `scripts/deploy-local.sh`.

### macOS installer

`packaging/macos/build-dmg.sh` builds `psms-macos-arm64.dmg` with pSMS.app (launcher `Contents/MacOS/launch` runs `psms desktop`; the CLI is inside as `psms`). It is ad-hoc signed, not notarized, so the first open needs right-click → Open or System Settings → Open Anyway. Name nothing in `Contents/MacOS` `pSMS`: the file system is case-insensitive and it would replace `psms`. CI builds it on the macOS runner and the release attaches it; the tar.gz stays available.

### Reply from anywhere

The goal: sign in from any computer, reply, and the Mac at home sends it through Messages while it is on. It works the same for papamo.dev accounts and self-hosted servers behind Cloudflare Tunnel, ngrok or similar.

- Web inbox: seals `{to, body}` with the archive key and queues it (`outbox-send` → hosted `POST /free/v1/outbox {envelope}`). The server never sees the recipient or text. Pending replies show under the conversation and update live; the sent copy arrives through the normal push feed.
- pSMS for Mac (`desktop-ui/src/relay.rs`): Settings → Reply from anywhere. For papamo.dev it signs in and gets a year-long `computer` session from `POST /free/v1/computers`; for self-hosted it takes the API URL and an owner or API token. The token and archive key live in the login Keychain (`dev.papamo.psms.relay`), so it keeps working after restarts. A background thread claims the outbox every 5 seconds, opens envelopes (or reads `to`/`body` from a self-hosted queue), sends through Messages, saves the sealed sent copy with `POST /messages`, marks it read and reports the result. Computers are listed and removed with phones on the web.
- The Mac must be on with pSMS open. Setting up replies turns on Open at login (a LaunchAgent, `dev.papamo.psms`, running `psms desktop`), so texts queued while the Mac was off or asleep send once it is back. Each claim records the computer's `last_used_at`; `GET /outbox` returns `computer_seen_at`, and the inbox explains a waiting reply with when the Mac was last online. Texts wait in the outbox meanwhile; a claim returns to the queue after five minutes without a result.
- Devices-only API (`src/device_api.rs`): `psms manage devices enable` or Settings → Your devices opens a second listener (default port 47840) that serves only `POST /v1/outbox` and `GET /v1/outbox/{id}`, accepts only `send`-scope keys and refuses peers outside private ranges (LAN, link-local, Tailscale 100.64.0.0/10, IPv6 ULA). It is plain HTTP, so use it on trusted networks or Tailscale.
- Gaps: the CLI and MCP queue texts on the local archive only; they cannot yet target a hosted account. The relay needs macOS for Messages; pSMS for Android sends through the phone's own SIM with the same claim and result calls.

### Outbox

Any surface can queue a text with `POST /v1/outbox {to, body}` (owner token, or an app token with the `send` scope from `psms manage access create send`). A sending device claims work with `POST /v1/outbox/claim`, sends it, and reports `POST /v1/outbox/{id}/result {status: sent|failed, error?}`. Claims return to the queue after five minutes without a result. `GET /v1/outbox/{id}` shows the status. The service never sends anything itself and drops the text once a device reports it sent. pSMS for Mac checks the queue every few seconds while it is open. pSMS for Android (below) claims with the phone's upload token and `?wait=25`, which holds the call open until a text is queued. Texts queued while the archive is locked are sent but not kept in the archive, because the desktop needs the key to seal the copy.

The desktop makes every change through the local API (`desktop-ui/src/api.rs`): stars, read status, contact edits, replies and the outbox. It finds the service from the `.ready` sidecar and the owner token in `local_credentials`, so it needs the archive service running to make changes; reading still opens the SQLite file. Archives on an external database still star through `psms storage desktop-star`. Settings manages API tokens, browser tokens, event webhooks and regional sync timing. Chrome and Firefox offer click-to-fill for recent site-bound codes. Install the extensions from the release ZIPs as described in the guide. Android capture is planned.

For an AI client, run `psms init` and register `psms mcp` as a stdio server. The tools support combined message filters, message lookup by UUID, contact expansion and paginated contact history. A recovery key enables local decryption and shares matching message content with the selected AI client.

The public product page, downloads and setup guide are available at [Papamo Software](https://www.papamo.dev/sms). Singapore, South America, North America and Warsaw run separate archives. Regional replication is asynchronous and checks available capacity. The default interval is six hours.

Hosted API keys can optionally last until revoked. Desktop pairing and self-hosted token management keep their separate existing lifetimes.

Webhook management: both HTTP APIs support single-destination GET and PATCH with the existing owner/API bearer. This HTTP integration change leaves individual read/edit controls for the desktop, CLI, MCP and hosted web inbox as a parity gap.

### pSMS for Android

The app in `android/` is a native Kotlin app (package `dev.papamo.psms`, Android 8+) that does on Android what the pSMS Capture shortcut does on iPhone and what the Mac relay does for sending. It is a capture and sending device, not an inbox: reading stays in the web inbox, desktop, CLI and MCP. It is distributed as an APK from GitHub Releases, not the Play Store, because Play restricts SMS permissions to default SMS apps.

- Pairing starts in pSMS, not in the app: the unpaired app only tells the person to open Connect a phone and scan the code. A pairing link (`psms://pair#s=<setup>`, the same base64 setup the pairing page reads) opens the app, which shows the server's host and asks to confirm, so a link alone never pairs. The app also claims `https://www.papamo.dev/sms/pair` as an Android App Link, which takes effect once the site serves `/.well-known/assetlinks.json` with the release signing fingerprint. Pasting the setup JSON is the fallback. Setups are kept encrypted with an Android Keystore key.
- Several archives can be paired at once. The one screen lists them with status, a per-server sending switch and Unpair. Each text is sealed separately for each archive and queued per archive.
- Receiving: an `SMS_RECEIVED` receiver seals each text with the archive key at once and queues only the sealed upload (`Queue.kt`). WorkManager posts it to `POST /messages` when online, with retries. The record adds `"source":"android"`, `"service":"SMS"` and `sent_at`. The message ID is derived from the sender, time, text and key (`Seal.recordId`, prefix `psms-android-v1`), so a repeat upload is stored once; a re-sealed repeat answers 409, which the app treats as stored.
- Sending: off by default. When on, a foreground service (type `remoteMessaging`, with a notification) calls `POST /outbox/claim?wait=25`, sends through `SmsManager`, reports `POST /outbox/{id}/result` and archives a sealed sent copy. It opens hosted envelopes with the archive key and reads plain `to`/`body` from a self-hosted queue.
- Texts typed in the phone's messaging app are copied too (`SentSync.kt`, needs READ_SMS), from pairing onwards, on each upload pass and every 30 minutes; at once while sending is on.
- It checks in daily with `POST /checkin`, like the pSMS Check-in shortcut.
- Server changes it needed: the phone's upload token may claim the outbox and report results (self-hosted and hosted), claims accept `?wait=N` up to 25 seconds, and hosted `sessions.claimed_at` records a phone's last claim so `computer_seen_at` covers phones. Apply `hosted/schema.sql` before deploying the hosted service.
- The sealing format is pinned by one vector in `src/decrypt.rs` (`android_uploads_open`) and `android/app/src/test/.../SealTest.kt`.
- Build: JDK 17 and the Android SDK (platform 35), then `./gradlew assembleDebug testDebugUnitTest` in `android/`. Its `ArchiveTest` runs the app's upload and send code against a live archive when `PSMS_ANDROID_TEST` is set. `local.properties` (the SDK path) is not committed.

Gaps, and why:

- No history import. Both servers order by upload time and no client reads `sent_at`, so old texts would appear as new and, on the free hosted plan, push out recent ones. It needs an original-time field on upload first.
- No RCS. Android gives third-party apps no access to RCS chats; only SMS is captured and sent. MMS is not handled yet.
- No contact cards: the app ignores `contact_card: wanted`, so names come from manual edits or another device.
- Two senders on one archive: whichever of pSMS for Mac and the phone claims first sends the text, from its own number. The outbox has no way to address a device yet.
- A sent copy uploaded by the phone is not marked read, because `POST /messages/read` needs an owner token.
- Inbox wording still says the Mac sends replies; the web inbox and desktop should name the phone when it is the sender.
- The hosted pairing page (`app/sms/pair/route.ts` and `public/psms-inbox/pair.js` in the site repository) shows Android steps on an Android phone: download the APK, **Open in pSMS** (a `psms://pair#s=…` link with the fastest region), allow SMS. The app's first message finishes the page and marks the phone ready. The download link points at `releases/latest/download/psms-android.apk`. That asset was uploaded by hand to v0.1.33; the release workflow does not build it, so the next tagged release breaks the link unless the APK is attached to it too.
- Self-hosted pairing has no code to scan for Android yet: the desktop and CLI give the setup JSON to paste. They should show the same `psms://pair#s=…` link as a QR.
- The inbox's Connect a phone dialog has an iPhone / Android choice. Phone-health wording elsewhere in the inbox still says iPhone.
- Unpairing works from both sides on hosted: the app's Unpair calls `DELETE /free/v1/pair` with its upload token, which removes it from the inbox's Phones list, and a `401` on upload, check-in (now every regular pass and each time the app opens) or claim makes the app forget that server and say so. A refused claim alone does not unpair, because a server from before phones could send (v0.1.33 and older) refuses it the same way; the app confirms with a check-in first. Self-hosted archives have one fixed upload token and no list of phones, so `DELETE /pair` does not exist there and the app ignores the 404; rotating the token still unpairs the phone through the 401.
- Hosted records each phone's kind in `sessions.client` (`Android` or `iPhone`) from the User-Agent of uploads and check-ins, and the inbox's Phones list shows it. A phone shows as plain Phone until its next upload or check-in. The desktop, CLI and MCP do not list hosted phones, so they have nothing to show.
- Android pairing from the inbox: the code is `https://www.papamo.dev/sms/pair?d=android#s=<setup>`. `d=android` makes the setup page show Android steps wherever it opens; on an Android phone the page starts the APK download by itself. Step 2 of the dialog shows a second code with `&go=1`, which sends a phone that has the app straight to it. `https://www.papamo.dev/.well-known/assetlinks.json` lists the release signing certificate, so Android opens either code in the installed app once it has verified the link. The setup page also has **Copy pairing code** for pasting into the app.
- Hosted recovery kit: the web inbox shows the kit once, when the archive's key is first made, and Settings no longer offers it again. Settings → Recovery has **Erase archive and start over** instead, which calls `DELETE /free/v1/archive` (owner sign-in only): it deletes every message with its attachments and reactions, contact cards, chats, the outbox, capture health and browser access, and removes phone tokens and pSMS app sessions that hold the old key. Public API keys and team memberships stay; team members need the new recovery words. The next Connect a phone makes a new key and shows a new kit. Self-hosted archives are unchanged: the desktop and CLI keep their own recovery and reset commands, and there is no CLI or MCP call for the hosted erase.
- Lost recovery key (web only): the unlock screen's **Forgot recovery key?** asks the site for a reset. The site calls `POST /free/v1/auth/reset` with its exchange key, and the pAutofill receiver emails the link (`/v1/account/reset/mail`) to the account's address. `papamo.dev/vault/reset#<token>` confirms through `/auth/reset/confirm` (`hosted/src/reset.rs`): one use, one hour. It deletes messages, contacts, the password backup, authenticators and phone and app sign-ins; the account, plan, API keys and connector addresses stay. `hosted/deploy/test_reset.py` covers it. The desktop app and CLI have no reset of their own because it is confirmed on the site.
- One kit for a 12-word account (web only so far): the web inbox can make a 24-word kit that opens passwords and holds the account's original messages key in an entry whose URL is `pvault:messages-key/<account>`, so phones keep sending with the old key. **Gap:** the desktop app, CLI and pAutofill don't read that entry yet, so they still ask for the 12-word kit.
- Release builds are signed when `android/keystore.properties` and `android/keystore/psms-release.jks` exist (`./gradlew assembleRelease`). Both are ignored by git and exist only on the maintainer's machine; losing them means installed copies can only be reinstalled, not updated. The signing certificate's SHA-256 is `d228ba32c678aba0cb3d07329550568b9dc0cc47ba09e0e9dfc99f6adbd104ad`. No CI job or in-app update yet.
- Tested on an Android 15 emulator (pairing by link, receiving, sending, two archives, unpair). Not yet run on a physical phone, so carrier sending, Doze and manufacturer battery limits are untested.

## Authenticator vault for pAutofill

`GET` and `PUT {prefix}/authenticator-vault` keep pAutofill's authenticators for self-hosters without a Papamo account, in the same `format=2` shape as autofill.papamo.dev: a revision and one sealed item per authenticator. The browser token reads and writes it. The extension and the desktop app seal each item with AES-256-GCM under HKDF(archive key, salt `psms`), so the server stores only ciphertext it cannot open. One vault per server, up to 50,000 items and a 32 MB body. A stale revision gets 409, and the clients merge and retry. No pSMS surface shows it, since there is nothing readable to show.

## Naming: pSMS and pVault

pVault is only the umbrella product name (and the authenticator vault). Everything about text messages is pSMS: the desktop app, the tray, the CLI, the MCP server, pSMS for Android, the hosted inbox, the iPhone shortcuts and the installers' visible names. Version 0.1.34 renamed the texts apps to pVault; the next release names them pSMS again. When you add text people read, call the texts apps pSMS.

These names say pVault on purpose; leave them:

- The GitHub repository `Papamo-Development/pvault`, the `pvault-*` release assets published beside the `psms-*` ones, and the update manifest URLs. Installed apps, the site and the updater fetch them by name.
- The setup-check senders: the shared shortcut (`examples/pSMS-Capture.shortcut`) sends `pSMS setup`, and `src/decrypt.rs` labels empty messages from older shortcuts `pSMS setup` too. The desktop app (`desktop-ui/src/archive.rs`) and the web inbox (`SETUP_SENDERS` in the site's `public/psms-inbox/inbox.js`) hide `pSMS setup`, `pSMS probe`, `pVault setup` and `pVault probe`: 0.1.34 to 0.1.36 filtered only the pVault spellings, so their setup checks showed as a conversation.
- The computer-token client name `pVault for Mac` that `desktop-ui/src/relay.rs` sends to `POST /free/v1/computers`: hosted servers from 0.1.34 to 0.1.36 accept only that spelling. `hosted/src/main.rs` accepts both `pSMS …` and `pVault …` in `APPS`; switch the client to `pSMS for Mac` once every hosted server runs that.
- The recovery kit: the PDF says pVault Archive Recovery Kit, the file is `pVault-Recovery-Kit.pdf`, and `src/kit.rs` calls it a pVault recovery kit, as pAutofill and the web inbox do. One kit unlocks the texts and pAutofill.
- `PVAULT_*` settings, read before `PSMS_*` and `PAPAMO_*`. Guides, CI secrets and service files use `PSMS_*`.

These internal names say psms or pSMS and stay that way whatever the product is called, because installed apps, existing archives or the published Shortcut depend on them:

- The `psms` and `psms-desktop` binaries and the `psms-*` release assets that the updater looks up.
- The macOS bundle folder `pSMS.app` and bundle ID `dev.papamo.psms`, the Linux desktop entry `dev.papamo.psms.desktop`, the Windows install folder `Papamo SMS`, its `pSMS.lnk` shortcuts and the open-at-login registry value `pSMS`. The Dock and Finder name comes from `CFBundleName` and `CFBundleDisplayName` in `packaging/macos/build-dmg.sh`.
- The Windows notification sender ID `pSMS`, the shared iCloud Shortcut named pSMS and the `examples/pSMS-*.shortcut` templates.
- Protocol and storage names: `/.well-known/psms`, `psms-contact-v1`, `x-psms-inbox`, data folders, keychain items, `papamo.dev/sms` and the authenticator vault salt `psms`.
- The "pSMS test one" text inside the shared encrypted test vector.

Renaming any of the bundle, install or Shortcut names needs a migration: ship both names for a few releases, move the old entry on first launch, then drop it.

The GitHub repository is `Papamo-Development/pvault`. Installed apps still ask for `keenplify/psms` and `Papamo-Development/psms`, which GitHub redirects as long as no new repository takes either name.


## Shared recovery prototype

The pVault CLI and hosted API support uploading and restoring an encrypted copy of a personal password vault with a user-held 24-word kit. The web inbox, pSMS Android app and pAutofill clients can use a derived SMS key. The pVault CLI currently owns the password backup and restore UI. Desktop, browser and MCP password backup interfaces have yet to ship.

The iPhone Actions shortcut uses its existing SMS key. The prototype records a phone’s reported capabilities on upload and check-in. Unknown devices and old Android versions do not report shared-kit support. First phone pairing locks a new hosted archive to its selected key format. Existing hosted accounts retain the original format. Neither phone pairing nor the archive erase command is a migration.

For existing hosted accounts, use the [shared-kit migration guide](docs/shared-kit-migration.md). The kit owner converts an encrypted export locally. After cutover, the SMS API and authenticator receiver require a writer credential derived from the new kit. Re-pair Android and reconnect pAutofill with that kit.

## Native password and authenticator tabs

Use Papamo account signs in through the browser. Enter the same 24 recovery words used for pSMS to open Passwords, Authenticators and Messages together. No local KDBX file or second vault password is required. Deploy the updated Papamo login callback and hosted password vault service together. Managed sign-in needs the version 2 encrypted callback with account-bound grants for both services.

Managed passwords and attached OTP fields use an encrypted KDBX snapshot. The 32 MiB transfer limit applies to a single encrypted snapshot across plans. Standalone authenticators use the encrypted pAutofill collection. Messages use the pSMS archive. The desktop refreshes while unlocked and offers Sync now. Concurrent changes can require a refresh before retrying a save. Local files and device-only authenticators are never uploaded automatically.

Open existing vault and Create vault still use a local password. Adding a password or authenticator saves to the open local KDBX file. Save linked copy stores a derived archive key in the protected pVault.SMS.v1 field. Anyone able to unlock that copy can access the corresponding archive. Session-only recovery and skipping the link remain available.

Lock clears the foreground session and leaves the background SMS service and existing Keychain configuration in place. The CLI can import setup links. Live codes and interactive browsing use the unlocked desktop session, which the archive API, MCP and web inbox do not share.

## Desktop password health

In Passwords, open Password health for local reuse and weakness checks. Weak means fewer than 15 characters or fewer than five distinct characters in the first 64. Check for breaches sends five hexadecimal SHA-1 prefix characters per distinct range to Have I Been Pwned over HTTPS with padding. The service can see the requesting IP, prefixes and timing. No account metadata, full hashes, SMS fields or authenticator secrets are part of a lookup. A match is evidence of password exposure only.

Local and Free vaults can check manually. Managed Plus currently uses the server-reported 5,000-authenticator allowance to identify eligibility. Daily scanning is opt-in per device and runs on the next unlocked tick after 24 hours. The Passwords toolbar flags newly matched entries compared with the previous successful scan. Checks stop on lock, vault replacement or disabling daily checks. The last 30 summaries, previous matched entry IDs and preference are encrypted in the local database under an account-specific key. History stays on the device. The archive API, CLI, MCP, web inbox and pAutofill lack an unlocked desktop password session. Adding checks there would require separate local access to password entries and consent.

## Desktop site icons

Password entries accept an optional website or domain in the KDBX URL field. The desktop uses embedded KDBX icons first. Website icons load by default. Choose Use initials in the notice or turn off Load website icons automatically in Vault settings. Existing opt-outs are honored per local vault or Papamo account on this device. Disabling cancels pending loads and hides downloaded icons. When enabled, the client posts only the hostname to https://icons.papamo.dev/v1/icon. Papamo can see the hostname and client IP. The proxy fetches /favicon.ico over HTTPS and caches sanitized images in memory for up to 30 days. Sites see the proxy IP. Credentials, saved paths, queries, cookies and referrers are excluded. If the service is unavailable the app uses initials without a direct fallback. See site-icons/README.md for installation and privacy limits. The local SQLite cache stores encrypted PNGs for 30 days and missing results for one day. Hostnames are indexed with a keyed hash. Local saves re-encrypt cached icons under the rotated file key without extending their expiration. Locking or replacing the vault cancels outstanding requests. Only public IPv4 destinations and bounded PNG or ICO responses are supported. Missing icons use entry initials. The separate archive API, MCP and web inbox do not receive vault domains or icons. The CLI has no graphical icon surface.


## Editing logins

Click a Password Health result, double-click a Passwords row or choose Edit login. The editor keeps the current password when the replacement field is empty. Updates preserve the entry UUID and other fields, and use KDBX history limits. Local edits save to the same file. pVault checks the ciphertext revision, verifies a staged encrypted file, locks the destination and checks for conflicts before atomic replacement. Reopen if another writer changed the vault. The CLI keeps its explicit new-file output contract. Papamo saves check the server revision before updating. This editor runs in the unlocked desktop session. The CLI import path and archive-only surfaces have no interactive password editor.

## Web vault parity

The active web client lives in the Papamo site's shared-recovery branch at
`/sms/inbox`. Its worker uses the same KDBX codec, save-version rules, database
operations, search and password scoring as the desktop app. To rebuild the
browser module, install the wasm32-unknown-unknown target for nightly-2026-11-26
and wasm-bindgen-cli 0.2.130. Run `web/vault/build.sh` with the absolute path
to the site's `public/psms-inbox/wasm` directory. Keep the generated JS and
Wasm together. In the site checkout run `npm run build`, `node tools/vault-route.mjs`
and, with Playwright and Chrome available, `node tools/vault-browser.mjs`.
The browser test intercepts network calls. It does not verify a live deployment.
The synthetic browser envelope in `tests/fixtures/web` is opened independently
by the desktop recovery test.

Browser file permissions determine whether a local edit can replace its
original file. A browser without writable handles downloads encrypted copies.
A changed original is preserved. Use a separate tab for each open database.
Hardware challenge-response and desktop OS integrations require the native
client. Team inbox permissions never unlock a personal password vault. A
remembered SMS key only restores messages. Health history is encrypted per
browser and daily checks require an unlocked, visible page. The website's
hosting limits still need a staging check for large encrypted requests.
