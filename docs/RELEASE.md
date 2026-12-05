# Release checklist

Use this before publishing a version. It assumes a Windows build machine with
the development prerequisites from `docs/DEVELOPMENT.md`.

## 1. Prepare

- [ ] Update the version in `apps/desktop/src-tauri/tauri.conf.json`,
      `apps/desktop/package.json` and `apps/desktop/src-tauri/Cargo.toml`.
- [ ] Update `CHANGELOG.md` and `PROJECT_STATUS.md`.
- [ ] `npm run check` passes.
- [ ] `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check`
      and clippy with `-D warnings` are clean.

## 2. Build

```powershell
npm run build:release
```

This fetches and verifies FFmpeg, freezes the engine, and builds the NSIS
installer. The result is:

```
apps/desktop/src-tauri/target/release/bundle/nsis/ClipForge-AI-Setup-x64.exe
```

## 3. Verify the installer

- [ ] Silent install into a temporary folder:
      `ClipForge-AI-Setup-x64.exe /S /D=C:\Temp\ClipForgeAI`
- [ ] The installed folder contains `ClipForge AI.exe`, the engine sidecar
      folder and the `ffmpeg` resources.
- [ ] Launching the installed app starts the engine (check the log).
- [ ] The uninstaller removes the installation and leaves
      `%LOCALAPPDATA%\ClipForgeAI` and the projects folder intact.
- [ ] Record the installer SHA-256:
      `Get-FileHash ClipForge-AI-Setup-x64.exe -Algorithm SHA256`.

## 4. Licensing

- [ ] `THIRD_PARTY_NOTICES.md` matches what is actually bundled.
- [ ] FFmpeg license text, our build configuration and the source offer are
      included.
- [ ] The bundled FFmpeg still reports no `--enable-gpl` and no `libx264`.
- [ ] Model weights are not in the installer.

## 5. Publish

- [ ] Tag `vX.Y.Z` and push it (the release workflow builds and attaches the
      installer), or upload it manually.
- [ ] Paste the installer SHA-256 into the release notes.
- [ ] Note any known limitations from `PROJECT_STATUS.md`.
