# Aurora Music QA

[Download the launcher ZIP](https://github.com/SmurfCat1234/Aurora-Viewer/raw/refs/heads/captures/music-previews/qa-downloads/aurora-music-qa.zip) and extract it. Keep its files together. Use a Viewer build that contains [PR #5947](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5947).

| Platform | Open the test menu |
| --- | --- |
| Windows | Double-click **music-qa.cmd**. Uses the Windows PowerShell included with Windows. |
| macOS | Double-click **music-qa.command**. Uses the built-in shell. |
| Linux | Open **music-qa.desktop** if your desktop supports launchers. From a terminal in this folder, run `sh ./music-qa.sh`. |

Pick a number. If asked for a Viewer, select the executable, macOS app bundle, or source checkout. Close the Demo to return to the menu. A compatible Viewer is enough for manual testing. Rust and the checkout's normal build tools are needed only for automated tests or building a Viewer from source. Demo uses example conversations and does not require a Second Life login. Live artwork and player playback need internet access.

| Numbered menu output | Demo opened from a music case |
| --- | --- |
| [![Numbered menu output with Demo and automated cases](images/menu.png)](images/menu.png) | [![Aurora Demo showing a SoundCloud playlist playing in chat](images/demo.jpg)](images/demo.jpg) |

## Run a specific case

Use `music-qa.cmd` on Windows in place of `sh ./music-qa.sh`. The launchers take the same options.

```text
sh ./music-qa.sh -Mode list
sh ./music-qa.sh -Mode demo -Case suno-album -Viewer "/path/to/Aurora Viewer.app"
sh ./music-qa.sh -Mode auto -Case all -Repo "/path/to/Aurora-Viewer"
sh ./music-qa.sh -Mode auto -Case workspace -Repo "/path/to/Aurora-Viewer"
```

Use `-DryRun` to display the command without running it. The launcher looks for a Viewer beside itself, in a nearby source checkout, in standard local install folders, or on PATH. You can also set `AURORA_QA_VIEWER`.

## What the menu covers

- **Spotify and Apple Music** cover tracks, albums, playlists and provider consent. Spotify also has a browser-only case.
- **Suno and SoundCloud** each have single-track, collection and provider consent cases. Suno may show a collection track list with **Listen on Suno**. SoundCloud treats a release compilation and a user playlist as sets.
- **YouTube Music** has separate single-track and playlist cases. The single track uses Aurora's existing YouTube player. The playlist covers manual and automatic track changes.
- **Playback and privacy** include replacing an offscreen player, one-card loading, saved approval and revocation. Start privacy cases with **Known sites** and the provider's permission cleared. Existing site trust can also allow previews.
- **Automated** `all` runs the focused catalog, chat scrolling and per-card regressions. `workspace` runs the full suite used by fork CI. `collections` and `provider-consent` run their individual regressions.

The launcher prints the selected case's verification steps before opening the Demo. [Demo screenshots](https://github.com/SmurfCat1234/Aurora-Viewer/tree/f2ea8c5c4d7b9e2f296f12d371289b4b0dc33a60/music-previews/c04a07446/collections).
