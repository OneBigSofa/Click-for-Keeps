# Click for Keeps

Screen capture and recording for Windows x64, by Eun-gyeol · Team One Big Sofa.

Press **Ctrl + Shift + C** to select a rectangle. The editor opens after capture.
Press **Ctrl + Shift + R** to select a recording area. Once recording, press the
same shortcut to stop and save. **F1** shows your current shortcuts, language,
audio options and folders. [English quick start and Korean guide](Click%20for%20Keeps%20사용법.txt).

## Where do my captures go?

Screenshots are copied to the Windows clipboard by default. PNG auto-save is
optional. Its default folder is Pictures → Click for Keeps. Recordings default
to Videos → Click for Keeps. Review your selected folders and Windows clipboard
sync settings if these should stay on one device. A folder may be redirected
to a network or cloud location. The app has no built-in upload service.

See [folder selection](src/folders.rs), [clipboard handling](src/native.rs),
[recording output](src/recorder.rs) and [preferences](src/resident.rs).
Settings live in local application data under Click for Keeps/keys-v2.txt.
Windows startup is opt-in. Turn it off before moving a portable build.

## Build from source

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

## Try a change

Search for “Stop & save” in [the recording panel](src/record_panel.rs) and
[the main window](src/studio.rs). Change a label, rebuild, and check both
languages. With an empty test window and audio disabled, try a short region
recording and a full-screen recording. Stop the first with the button and the
second with your shortcut. Play both files and check the destination, duration
and visible area. Do not record private information for a bug report.

## Code signing policy

This source build is unsigned. Building locally requires no signing keys.
The packaging scripts are separate from the app build. Do not use an existing
release package as evidence that a modified copy has been tested or signed.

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
