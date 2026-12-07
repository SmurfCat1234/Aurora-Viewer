# Aurora chat music preview QA

Run the manual scenarios against [PR #5947](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5947) or a build containing it. The Launcher runs Aurora's offline Demo, which uses example accounts and conversations. Public music artwork and players still need network access.

## Prerequisites

Use PowerShell 7 (`pwsh`) on Windows, macOS or desktop Linux. For automated tests or to build from source, use the checkout's normal Rust and platform dependencies. For a prebuilt Viewer, use `-Viewer` with the executable path. On macOS, specify the executable inside the app bundle's `Contents/MacOS` directory. Set `-Repo` to the source checkout when testing a development binary that needs checkout-relative resources.

```text
pwsh -NoProfile -File ./music-qa.ps1 -Mode list
pwsh -NoProfile -File ./music-qa.ps1 -Mode demo -Case apple-track -Repo "/path/to/Aurora-Viewer"
pwsh -NoProfile -File ./music-qa.ps1 -Mode demo -Case spotify-track -Viewer "/path/to/viewer-executable"
pwsh -NoProfile -File ./music-qa.ps1 -Mode auto -Case scroll -Repo "/path/to/Aurora-Viewer"
pwsh -NoProfile -File ./music-qa.ps1 -Mode auto -Case all -Repo "/path/to/Aurora-Viewer"
```

Use `-DryRun` to print the chosen command. Quit the Demo before starting the next case. For Apple Music and SoundCloud, the Demo shows several cards in one conversation. Choose the item listed for your case.

## Manual cases

| Case | What to do and what to expect |
| --- | --- |
| `spotify-track` | Check the ZARD title, credit and art before expanding. Click Play. Look for the inline player and an active preview. Try the provider's Play control if it needs an extra click. |
| `spotify-album` | Expand POP CUBE. Verify the track list and select a different track. |
| `spotify-playlist` | Expand the R&B playlist. Verify the current track indicator and use Next. |
| `spotify-handoff` | Click the external-link icon with Spotify installed and closed. Verify the browser opens the catalog page and the desktop app opens the same item. Repeat on a machine without a registered Spotify handler and verify the browser still opens. |
| `apple-track` | Verify Dreams shows its title, art and Fleetwood Mac before expansion. Click the Apple player’s Play button and watch elapsed time. |
| `apple-album` | Expand 1989. Verify the track list and play a track. |
| `apple-playlist` | Verify Today’s Hits shows the playlist title, art and the editor when available. Expand and play one item. |
| `youtube` | Open the NCS playlist. Verify the timer, previous/next and automatic advance when the track ends. |
| `suno` | Expand the song. Click Play in the Suno player and verify elapsed time moves. |
| `soundcloud-track` | Open Poland. Verify the waveform and playback timer. |
| `soundcloud-set` | Open Monstercat Uncaged Vol. 1. Choose a different track and verify the timer restarts on that track. |
| `switch-player` | Open POP CUBE, scroll it out of view and click Play on 1989. Verify the new player stays in view and the previous audio stops. |

Record the OS and build revision, the case, the observed result and any provider message. The handoff should preserve the browser opening even if the app is unavailable. Playback duration depends on the provider and account.

## Automated cases

`catalog` runs the music-module tests. `spotify-uri`, `apple-redirect` and `metadata` run individual cases from that suite. `scroll` runs the two chat player position regressions. `all` runs the catalog and scroll suites, including the individual cases. This runs the repository's Rust tests and avoids provider requests. The manual cases cover native app opening, actual streaming, and provider UI.
