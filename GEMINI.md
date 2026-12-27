# OLIViewer Project Rules (Downstream Fork of Aurora Viewer)

These rules apply to all work in this repository (OliveiraLands / OLIViewer) alongside `AGENTS.md`.

## 1. Branding: `OLIViewer` in UI, `Aurora Viewer` only in Documentation & About

- **All user-facing UI text MUST use `OLIViewer`** — never display `Aurora` or `Aurora Viewer` as the application name in menus, dialogs, tooltips, notifications, settings, login/loading screens, window titles, or error messages.
  - This includes all Fluent locale catalogues in `crates/aurora-i18n/locales/*.ftl` (both single-line values after `=` and indented multi-line continuations) as well as `brand.local.json` (`app_name`, `third_party_notice`) and `crate::brand::APP_NAME` usages.
  - Whenever merging from `upstream/main` or adding/editing UI strings, audit all modified and new locale values and replace UI references to `Aurora Viewer` or standalone `Aurora` (and localized forms such as `Auroraビューア`) with `OLIViewer`.
- **Always preserve the upstream `Aurora Viewer` reference in documentation and About:**
  - **About window & legal notices** (`crates/aurora-viewer/src/ui/about.rs`, `NOTICE.md`, `TRADEMARKS.md`, `brand.local.json` `modified_notice`): MUST keep the reference to upstream **Aurora Viewer**, its GPLv3 copyright/license notices, and upstream links (GPLv3 §§4–5).
  - **Documentation** (`README.md`, `ARCHITECTURE.md`, `docs/`, code comments): keep accurate references to upstream **Aurora Viewer** as the base project.
- **Do NOT rename technical/protocol identifiers:**
  - Fluent message keys (left side of `=`) and comments (`# ...`) in `crates/aurora-i18n/locales/*.ftl`.
  - Inventory folder names used by the viewer/protocol (`#Aurora/...`, `#RLV/~AuroraSelfTest`).
  - Third-party software/server names (`Aurora-Sim`).
  - URLs (`https://aurora-viewer.org`, `secondlife/Aurora%20Demo`, GitHub upstream URLs).
  - Environment variables (`AURORA_*`), crate names (`aurora-*`), and Rust module/symbol names.

## 2. Merging Upstream (`upstream/main`)

- **Always prioritize our project's changes when pulling and merging from upstream:** when resolving conflicts with `upstream/main`, favor OLIViewer's local changes over upstream and adapt/integrate upstream updates around them rather than overwriting our code.
- **Strictly preserve mobile and OpenGL functionality:** never drop or break OLIViewer-specific implementations during an upstream pull or merge — especially mobile support (Android target, `lib.rs` entry point, mobile/touch UI layouts, and mobile defaults/optimizations) and OpenGL/GLES support (`glow_backend` compatibility renderer), as well as branding and `README.md`.
- After resolving conflicts, run the UI branding check on `crates/aurora-i18n/locales/*.ftl`, verify `cargo check --workspace` and `cargo test -p aurora-i18n`, and do not commit unless explicitly requested by the user.

## 3. Document New Features in `README.md`

- **Whenever adding new features, document them in `README.md` if they are relevant** (user-facing features, backend capabilities, controls, build flavors, or packaging updates).
- Before every `git commit` / `git push`, review whether the changes introduce relevant additions and update `README.md` (and platform docs such as `docs/ANDROID.md` when applicable) in the same commit.
