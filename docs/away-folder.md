# Away folder (optional encrypted relay)

Fuwa can merge changes through a **folder you choose** when your devices cannot see each other on the local network. Each device writes an encrypted blob (`fuwa-<device-id>.bin`). Nothing is plaintext in that folder, and **the away key never lives there**.

The feature is **off by default**. Fuwa does not upload data, call cloud APIs, or sign in to Google. On Android, “Google Drive” means a folder the **Drive app exposes** through the system document picker — the same as any other SAF folder.

## How it works

1. Turn on **Away folder** in Sync settings and pick a folder.
2. While the folder is on, the app writes this device’s sealed copy after each save (debounced), after a LAN sync, on each quiet auto-sync tick, and once right after you pick the folder. It also merges other devices’ blobs whenever it checks the folder, even when no paired peer is reachable.
3. Paired devices learn the away key over the existing Noise sync channel (same as today).
4. A device that was **never paired** can **import** the key using a passphrase-protected export (QR or text) from a device that already has the folder on.

## Android (Drive or any cloud folder)

1. Install the Google Drive app (or another provider) and sign in there — not inside Fuwa.
2. In Fuwa → Sync → **Pick folder**.
3. Choose **Drive** (or your provider) and select or create a folder (for example `Fuwa`).
4. Grant access when Android asks. Fuwa keeps a **persistable tree URI** and reads/writes through the Storage Access Framework only.

## Linux / Windows (rclone, Google Drive for desktop, etc.)

1. Mount or sync your cloud folder outside Fuwa (for example `~/GoogleDrive/Fuwa` via rclone).
2. In Sync settings, **Choose folder** and select that path.
3. If the mount is slow or briefly offline, Fuwa **skips the pass** and tries again later — it does not wipe config or corrupt local data.

## Privacy

- Ciphertext only in the folder.
- No Fuwa telemetry, accounts, or Google APIs.
- Export codes wrap the key with **your passphrase** (Argon2id + ChaCha20-Poly1305; older codes still import); wrong passphrase fails closed.

## Optional snapshots

You can keep the last **N** extra sealed copies in the same folder (default **5**, off by default). They are encrypted the same way as the live blob.