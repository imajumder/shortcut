# Privacy

ClipForge AI is designed to work entirely on your computer.

- No account, sign-in, subscription or API key is required.
- Videos, audio, transcripts, thumbnails and renders are **not uploaded** by the
  application. There is no cloud processing path in the product.
- No analytics or telemetry is sent. The app does not contain an analytics SDK.
- The app makes network requests only for actions you explicitly start:
  downloading an AI model or checking for an update (both optional and
  disabled by default for updates until implemented).
- Logs are written locally to `%LOCALAPPDATA%\ClipForgeAI\logs` and never leave
  the machine. They may contain file paths; review them before attaching them to
  a bug report.
- Your original media files are never modified. ClipForge reads them and writes
  new files under the project's `exports/` folder.
- Uninstalling does not delete your projects or downloaded models unless you
  explicitly choose to remove application data.

A future release may add an opt-in crash reporter. It will be off by default,
show exactly what is collected, and never include video, audio or transcript
content.
