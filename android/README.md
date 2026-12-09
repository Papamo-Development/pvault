# pVault for Android

A native Android app (Kotlin, Android 8+) that copies SMS to a [pVault](https://www.papamo.dev/sms) archive and sends texts queued there. Each text is sealed with the archive key on the phone, so the server stores it without being able to read it. It is the Android counterpart of the pVault Capture shortcut on iPhone and of pVault for Mac's sending.

It is distributed as an APK, not through the Play Store, which restricts SMS permissions to default SMS apps.

## What it does

- **Pairing:** starts in pVault, on the web or a self-hosted server. Connect a phone shows a code; a pairing link (`psms://pair#s=<setup>`, or `https://www.papamo.dev/sms/pair#s=<setup>` once the site lists this app) opens the app, which asks to confirm the server before pairing. Pasting the private phone setup (`{"endpoint", "token", "key"}`) works too. Setups are kept encrypted with an Android Keystore key.
- **Several servers:** a phone can be paired with more than one archive, such as a papamo.dev inbox and a self-hosted server. The app's one screen lists them, each with its status, a sending switch and Unpair. Every text goes to every paired archive, sealed with that archive's key.
- **Receiving:** each incoming SMS is sealed at once and queued; uploads go to `POST /messages` when online, with retries.
- **Sending** (off by default, per server): a foreground service waits on `POST /outbox/claim?wait=25`, sends through the phone's SIM and reports the result.
- **Sent texts:** texts typed in the phone's messaging app after pairing are copied to the archive too.
- **Check-in:** once a day, so the inbox can warn when the phone stops sending.

It does not import old history, read RCS chats or handle MMS. The pVault repository's HANDOFF.md lists the gaps and the server contract.

## Build

Install JDK 17 and the Android SDK (platform 35, build tools 35), and point `local.properties` at the SDK:

```
sdk.dir=/path/to/android/sdk
```

```sh
./gradlew assembleDebug testDebugUnitTest
```

The APK is written to `app/build/outputs/apk/debug/app-debug.apk`. Debug builds may use a plain `http://` archive for development; release builds require HTTPS.

## Tests

`SealTest` pins the sealing format to the same bytes as `android_uploads_open` in the pVault archive (`src/decrypt.rs`). `ArchiveTest` runs the app's upload and send code against a live archive when this is set:

```sh
PSMS_ANDROID_TEST="<messages endpoint> <upload token> <archive key> <owner token>" ./gradlew testDebugUnitTest
```

## Privacy

Message text, senders and credentials are never logged. Only sealed uploads are written to the phone's storage.

Licensed under AGPL-3.0, like pVault.
