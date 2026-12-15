# CrismiLauncher — Mojang AppID review notes

This file is maintained with the code. It lists what was checked in the repository, what was
changed, and what still needs external validation. It does not claim approval by Mojang or Microsoft.

## 1. Issues found in the code (before this review)

| # | Issue | Where | Status |
|---|-------|-------|--------|
| 1 | Launch fell back to an offline profile with a local username when no account was signed in | `src/main.rs` (`resolve_auth`), GUI offline checkbox | **Fixed**: no fallback; offline exists only with `--features dev-tools` |
| 2 | `--offline` was documented as a way to play without verification | `README.md` | **Fixed**: documentation rewritten |
| 3 | The client identifier could be replaced at runtime (environment variable, configuration file, "Advanced" field) | `src/main.rs` (`client_id`), GUI settings | **Fixed**: runtime override only in `dev-tools` builds |
| 4 | Ownership was checked only as "the entitlements list is not empty" | `src/auth.rs` (`minecraft_login`) | **Fixed**: `owns_minecraft` requires `game_minecraft` or `product_minecraft` (unit-tested) |
| 5 | Launcher icon was a grass/dirt checker pattern, close to a Minecraft block | `assets/crismilauncher.png` | **Fixed**: replaced by an original abstract ring icon |
| 6 | Entitlement responses are not verified by signature | `src/auth.rs` | **Open** (see section 5) |
| 7 | The access token is passed to the game on its command line | `src/launch.rs` | **Open**, same as the official launcher's model; visible to processes of the same user during play |

No cape, skin or texture-modification code exists in the repository (checked with a search for
`cape` and `skin` in `src/`).

## 2. Authentication architecture

1. Device-code sign-in in the browser (`login.microsoftonline.com`, consumers tenant, scope `XboxLive.signin offline_access`).
2. Xbox Live user authentication, then XSTS authorization (`RETAIL` sandbox, relying party `rp://api.minecraftservices.com/`).
3. Minecraft Services login (`login_with_xbox`).
4. Entitlements check (`entitlements/mcstore`): the account must own Minecraft Java Edition.
5. Profile lookup (`minecraft/profile`): a missing profile stops sign-in with a clear message.
6. Refresh token stored in `account.json` (permissions 600 on Linux). A Minecraft session is cached until shortly before expiry.

## 3. Behaviour on failure

- Network error, invalid response, HTTP 403 on `login_with_xbox`, missing ownership, or expired
  refresh token: sign-in fails with an explicit message. The game is not launched.
- There is no offline fallback in the public build.
- The 403 message tells the user that the identifier has not been approved yet.

## 4. Separation of test and production

- `dev-tools` is a Cargo feature, off by default. `cargo build --release` produces the public build.
- Offline identity, custom client identifier and the related settings exist only when the feature is
  enabled at compile time. A public build has no code path for them.
- Tests use no real credentials: they check `owns_minecraft`, session-cache expiry, and language tables.

## 5. Items that still need work or external validation

- Verify the signature of entitlement responses (Mojang recommends signed JWTs). Not implemented yet.
- Mojang/Microsoft must approve the AppID; the launcher cannot confirm this on its own.
- Full end-to-end sign-in and launch on a real account has to be tested by the maintainer.
- Icon and name: confirm with Mojang's trademark guidelines that the name and icon are acceptable.

## 6. Tests

Run `cargo test --bin crismilauncher` (public features) and `cargo test --bin crismilauncher --features dev-tools`.
Results are recorded in the commit message of each release.

## 7. Draft request (English)

> **Subject: CrismiLauncher — request for re-review of AppID**
>
> Hello,
>
> CrismiLauncher is an independent, non-commercial, open-source launcher for Minecraft: Java Edition,
> written in Rust, for Linux and Windows. It is not affiliated with Mojang or Microsoft.
>
> Since your previous review we have made the following changes:
>
> - Public builds no longer offer any offline or local-username play. Without a signed-in account that
>   owns Minecraft: Java Edition, the game does not start.
> - Development options (offline identity, custom client identifier) are compiled out of public builds.
> - Ownership is checked against the entitlements list for `game_minecraft` / `product_minecraft`.
> - Our launcher icon has been replaced with an original design.
> - The README and the included review notes describe the actual behaviour.
>
> Remaining work: entitlement signature verification (in progress).
>
> We would be grateful for a new review of our AppID. Please tell us if anything else is needed.
>
> Thank you.
