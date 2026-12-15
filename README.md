# CrismiLauncher

A launcher for Minecraft: Java Edition, written in Rust (Linux, and Windows builds).
CrismiLauncher is an independent, non-commercial, open-source project. It is not affiliated with,
endorsed by or sponsored by Mojang Studios or Microsoft.

## Requirements

- A Microsoft account that owns Minecraft: Java Edition. The launcher checks ownership at sign-in
  and refuses to launch the game otherwise.
- Java 21 for recent Minecraft versions (`sudo apt install openjdk-21-jre-headless`).
- Rust (rustup.rs) only if you compile the project yourself.

## Installation

    ./install.sh              # builds and installs into ~/.local
    ./build-appimage.sh       # or builds an AppImage

Windows: see the GitHub Actions workflow `.github/workflows/windows.yml`.

## Usage

Interface: `crismilauncher-gui`. Terminal: `crismilauncher`.

    crismilauncher login                         # sign in with your Microsoft account
    crismilauncher install 1.21.4 --name survival
    crismilauncher launch survival               # uses the signed-in account
    crismilauncher logout

Mods come from Modrinth (no key needed). CurseForge needs an API key (see below).
Modpacks (Modrinth `.mrpack`) create an instance with their own mods and files.

## Sign-in and account security

- Sign-in uses the Microsoft device-code flow in the browser. The launcher never asks for your
  Microsoft password.
- Sign-in chain: Microsoft OAuth → Xbox Live → XSTS → Minecraft Services. Ownership of Minecraft
  Java Edition is checked before the game can start.
- The refresh token and the short-lived Minecraft session are stored in `account.json` with
  permissions 600 on Linux. Logging out deletes that file.
- No token is written to the journal. Tokens are passed to the game process at launch.
- The launcher uses only the official client identifier of CrismiLauncher. It cannot be
  replaced in a public build.

## No offline play in public builds

Public builds do not have an offline mode and do not fall back to an offline profile when sign-in
fails. Without a verified account, the game does not start.

Development builds (`cargo build --features dev-tools`) include an offline mode and a custom client
identifier for testing. These options do not exist in public builds: they are compiled out, not
just hidden, so they cannot be enabled by a flag, an environment variable or a configuration file.

## Development build (not for distribution)

A separate development build, named **CrismiLauncher DEV**, keeps the offline mode for testing
without an account. It is built with the `dev-tools` feature and shows a red warning banner.

    ./build-appimage.sh --dev            # AppImage: CrismiLauncher-DEV-<version>-x86_64.AppImage
    cargo build --release --features dev-tools

Do not distribute the development build publicly. It can launch the game without ownership checks.

## Skins, capes and game assets

CrismiLauncher does not add capes, does not modify skins and does not redistribute Minecraft
assets. Game files are downloaded from Mojang's own servers, as published, at launch time.

## Mods and modpacks

- Mod and modpack files are downloaded from the platform that hosts them (Modrinth, CurseForge),
  never bundled with the launcher. Each file is checked against its published SHA-1 hash.
- The mod detail view shows the author, the description and the license where available.
  Support the author on their own platform or donation page.

## CurseForge

CurseForge's search endpoint requires a "Third-Party API Key", approved through CurseForge's
application form. A key created on the Studios console does not give access to search.
Set the key in Settings → CurseForge, or with `CRISMILAUNCHER_CURSEFORGE_KEY`.

## Languages

French, English, Spanish, German and Portuguese are available in Settings → Language.
Translation coverage is partial: some messages, including command-line output, are still in French.

## Data

- `~/.local/share/crismilauncher/cache/` : shared downloaded files (verified by hash)
- `~/.local/share/crismilauncher/instances/<name>/` : one folder per instance
- `~/.local/share/crismilauncher/account.json` : account session (permissions 600)
- `~/.local/share/crismilauncher/config.json` : settings (language, theme, background, CurseForge key)

## Known limitations

- Quilt, Forge and NeoForge installs run the official installers; they are long and not yet
  tested end to end on every version.
- Entitlement signatures are not yet verified cryptographically (see docs/MOJANG_APPID_REVIEW.md).
- Native libraries of very old Minecraft versions are not extracted.
