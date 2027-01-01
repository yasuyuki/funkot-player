# Current-track local API

On Windows, a companion tool can read Funkot's current track from a small loopback-only HTTP endpoint. It is disabled unless the process environment sets a non-zero port.
After building the Windows executable using the existing [Windows build instructions](../README.md#running-the-desktop-build), close that test instance if it is already running. From this repository root in PowerShell:

```powershell
$env:FUNKOT_CURRENT_TRACK_PORT = '43123'
& .\src-tauri\target\release\funkot-player.exe
```

Restart Funkot after changing the value.

Request `GET http://127.0.0.1:43123/now-playing` (replace the port as needed):

```json
{"version":1,"title":"Track title","artist":"Artist","playing":true}
```

The [AEL spec](../.ael/contracts/external.k) defines the refused requests, the port setting and what the endpoint does not provide. [FP-ORCH-017](../.ael/contracts/orchestration.k) defines what the fields mean, and [the schema](../spec/schemas/now-playing.schema.json) their form.

The port above is an example, not a fixed application port. Configure the same port in
DJ Live Text and apply its settings. A received track is only a candidate: use its 曲紹介
button to send it.

The manual Windows workflow also uploads `funkot-player-windows-portable`: the exact executable
used by the native smoke test and any adjacent DLLs. Extract the artifact to its own folder,
close the existing Funkot instance, open PowerShell in that folder, and launch it without an
installer:

```powershell
$env:FUNKOT_CURRENT_TRACK_PORT = '43123'
& .\funkot-player.exe
```

This build uses Funkot's normal application data location, so do not run it alongside another
Funkot instance. It is an unsigned development artifact, not a new Store release.

This environment variable applies to the process launched from that shell. It does not enable
an already running instance or imply support for Store activation.

The Windows workflow tests the compiled process's idle response and listener shutdown. Real
music playback, installed MSIX/Store behavior and simultaneous capture remain manual acceptance.
