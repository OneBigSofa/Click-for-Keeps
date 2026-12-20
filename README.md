<p align="center">
  <img src="docs/icon.png" width="76" height="76" alt="">
</p>
<h1 align="center">Click for Keeps</h1>
<p align="center">
  <strong>Screenshots &amp; Screen Recording for Windows</strong><br>
  <em>Capture the smile. Record the laugh.</em>
</p>

<p align="center">
  <strong>Take a screenshot.</strong> Add arrows or draw on it, then copy it or save it as a PNG.<br>
  <strong>Record your screen.</strong> Save an MP4 with system audio, your voice, both, or no sound.
</p>

<p align="center">
  Free and open source · No ads · English and Korean<br>
  <strong><a href="https://github.com/OneBigSofa/Click-for-Keeps/releases/tag/v1.4.14">Download v1.4.14 for Windows x64 →</a></strong><br>
  Unsigned preview · Installer, setup bundle or portable ZIP · <a href="#code-signing-policy">Code signing policy</a>
</p>

**New in 1.4.14:** Drag any edge or corner to resize the window. Setup now preselects a desktop shortcut and starting in the tray at Windows sign-in. You can uncheck either option.

![The 1.4.13 home screen with Select area, Window, Fixed size, Scroll capture and Full screen above the recording controls](docs/home.png)

## Get started

On the [download page](https://github.com/OneBigSofa/Click-for-Keeps/releases/tag/v1.4.14), choose **Installer** to install the app, **Setup bundle** for the same installer with the guide and license files, or **Portable** to run without installing.
Neither the installer nor the app is digitally signed. Windows may show a SmartScreen warning or list the publisher as unknown.

### Take a screenshot

Open Click for Keeps. You can leave it minimized while you work.
Press **Ctrl + Shift + C** and drag around the part of the screen you want to share.
The editor opens with your capture. Press **A** and drag an arrow toward the spot.
Use **Ctrl + C** to copy the annotated image or **Ctrl + S** to save it as a PNG.
Use **Ctrl + Z** to undo and **Ctrl + Y** to redo.

### Capture a page longer than your screen · 1.4.13

Want to send a weekend itinerary in one image? Start anywhere on the page.

1. Press **Ctrl + Shift + S** and drag around the part of the window that scrolls.
2. Scroll up or down, keeping some of the previous screen in view. Or choose **Auto scroll** to move down automatically.
3. Click **Done**. In the editor, press **R** and draw a box around the time you want to highlight.

<p align="center">
  <img src="docs/editor.png" width="800" alt="A 752 × 1530 itinerary in the editor at 100% zoom, with Saturday’s schedule outlined in red and a scrollbar on the right">
</p>

Drag the scrollbar or hold down the mouse wheel and drag to move around. Turn the wheel to zoom. **Fit** shows the whole image.
Copy and **Save PNG** include the entire capture, not just the part in view.

Check the joins before sharing. Repeating patterns or a large jump can leave a gap or duplicate a section.

### Record your screen

Record in **MP4** at **15 or 30 fps**. Larger areas are scaled down to fit **1920 × 1080** in landscape or **1080 × 1920** in portrait.

1. Choose a frame rate in **Video settings**. For sound, turn on **PC audio** to capture system audio, **Mic** to narrate, or both.
2. Press **Ctrl + Shift + R** and drag to select an area. To record a window or all displays instead, choose **Record window** or **Record full screen** on the home screen.
3. If the setup window is in the way, click **Mini view**. For an area or window, drag the size tag (shown below as **1024 × 576**) to move the frame. Drag an edge or corner to resize it.
4. Click **Start recording** (or **Record** in Mini view). Press **Ctrl + Shift + P** to pause or resume.
5. Press **Ctrl + Shift + R** to stop and save. Click **Recordings** on the home screen to find your MP4.

<p align="center">
  <img src="docs/recording.png" width="620" alt="Mini view before recording: a 1024 × 576 frame around a moonlit lake, with a draggable size tag above it and PC audio enabled">
</p>

**Record window** captures a fixed area of the screen. Keep the window in place and avoid covering it with other apps.

The capture and recording shortcuts work while the app is minimized. To change a shortcut, open **F1 → Shortcuts**, click its card and press the new keys. You can also switch languages or choose a save folder in Settings.

[User guide (English and Korean)](Click%20for%20Keeps%20사용법.txt) · [Report a problem](https://github.com/OneBigSofa/Click-for-Keeps/issues)

## Privacy policy

Click for Keeps and its installer do not send screenshots, recordings, audio,
settings or usage data to Team One Big Sofa or an analytics service. They do
not transfer information to other systems unless you direct them to do so.

### Where do my captures go?

Screenshots are copied to the Windows clipboard by default. PNG auto-save is
optional. Its default folder is Pictures → Click for Keeps. Recordings default
to Videos → Click for Keeps. Review your selected folders and Windows clipboard
sync settings if these should stay on one device. A folder may be redirected
to a network or cloud location. The app has no built-in upload service.

If you report a problem on GitHub, the issue is public. Remove private details
from any images or logs before posting.

## Code signing policy

**The [v1.4.14 installer and portable app](https://github.com/OneBigSofa/Click-for-Keeps/releases/tag/v1.4.14) are unsigned.**
Both come from the [Windows build for v1.4.14](https://github.com/OneBigSofa/Click-for-Keeps/actions/runs/50696965410). The SHA-256
checksums on the release page help you verify that your download matches
the published file. They do not verify the publisher's identity.

### Who is responsible

- **Author and code reviewer:** Eun-gyeol develops Click for Keeps and reviews
  changes proposed by contributors without commit access. This includes
  changes to dependencies, the installer, build scripts and GitHub Actions workflows.
- **Committer and maintainer:** [@butzzi-art](https://github.com/butzzi-art)
  checks the review findings and test results before deciding whether to
  merge each contribution.
- **Signing and release approver:** [@butzzi-art](https://github.com/butzzi-art)
  decides which builds to publish on [GitHub Releases](https://github.com/OneBigSofa/Click-for-Keeps/releases),
  our only official download source. Every signing request will require
  separate manual approval from this maintainer.

### How signing would work

Our [Windows workflow](https://github.com/OneBigSofa/Click-for-Keeps/actions/workflows/windows.yml)
tests the app and compares both installer languages with the portable package.
It does not sign or publish files. We plan to apply for free code signing
through [SignPath.io](https://signpath.io/) with a certificate issued to the
[SignPath Foundation](https://signpath.org/). No signing service is active.

Before signing begins, all project members must use multi-factor authentication
on both GitHub and SignPath. Only our own binaries built from a reviewed
release tag on GitHub-hosted runners will be eligible. For each request, the
approver must verify the source commit, confirm that tests and package checks
passed, and match the product name and version to the intended release.

See our [privacy policy](#privacy-policy) for how the app and installer handle your data.

## For developers

<details>
<summary>Source guide, build instructions and packaging checks</summary>

See [folder selection](src/folders.rs), [clipboard handling](src/native.rs),
[recording output](src/recorder.rs) and [preferences](src/resident.rs).
Settings live in local application data under Click for Keeps/keys-v2.txt.
Starting with 1.4.14, interactive setup preselects a desktop shortcut and
starting in the tray at sign-in. Uncheck either during setup. Change startup
later in Settings → General. Portable builds do not register automatically.

### Build from source

Use Windows x64, the Rust GNU toolchain, and the Windows .NET Framework
resource converter (cvtres.exe) or windres. Use a short ASCII path, such as
`C:\dev\click-for-keeps`, for the GNU linker. From the project root:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
cargo +stable-x86_64-pc-windows-gnu test --locked --release
cargo +stable-x86_64-pc-windows-gnu build --locked --release
```

The first build downloads dependencies. The executable is
`target\release\hancut-resident.exe` unless you set a custom Cargo target
directory. The internal Cargo name is historical. Save your work and quit
any running copy from the tray before testing, or the existing copy will open.

### Package and verify on Windows

Use PowerShell 7 with the same Rust toolchain and the 64-bit .NET Framework
compiler installed. From the repository root:

```powershell
./installer/Build.ps1
./installer/Verify.ps1
```

The build downloads WiX 3.14.1 binaries on first use and checks their SHA-256
before use. It writes the portable ZIP and bilingual setup EXE to the project
root. Verification extracts both embedded MSIs without installing the app,
checks the language and upgrade settings, and compares their payloads with
the portable package. Build artifacts are not part of the source repository.

### Try a change

Search for “Stop & save” in [the recording panel](src/record_panel.rs) and
[the main window](src/studio.rs). Change a label, rebuild, and check both
languages. With an empty test window and audio disabled, try a short region
recording and a full-screen recording. Stop the first with the button and the
second with your shortcut. Play both files and check the destination, duration
and visible area. Do not record private information for a bug report.

### Automated checks

[Windows build](.github/workflows/windows.yml) runs on a GitHub-hosted Windows
x64 runner for pushes to `main`, version tags (`v*`), pull requests to `main`
and manual runs. It pins the Rust GNU toolchain, uses the checked-in Cargo.lock
and runs the tests and packaging checks above. The run summary lists hashes
for that run only. Rebuilding the same source can produce different hashes.
Local builds need no signing keys.

Normal runs discard the packages. To keep an unsigned build for review,
manually dispatch the workflow on a matching version tag (for example,
`gh workflow run windows.yml --ref vX.Y.Z -f keep_packages=true`, replacing
`X.Y.Z` with the version). This opt-in artifact contains the installer and
portable ZIP, **visible to signed-in GitHub users** for up to seven days.
It does not create or update a release.

</details>

## License

Click for Keeps is free software under the [GNU General Public License,
version 3 only](LICENSE) (`GPL-3.0-only`), without warranty. You may use,
modify and redistribute it, including commercially, under those terms.
When distributing binaries, make the corresponding source available as
required by section 6. For downloads, provide the matching source alongside
each binary release.

Third-party components retain their respective licenses. See
[dependencies](src/THIRD-PARTY-NOTICES.txt) and
[NanumGothic](src/fonts/OFL.txt).

---

<p align="center">Developed by <strong>Eun-gyeol</strong> · <a href="https://onebigsofa.org/">Team One Big Sofa</a></p>
