# Aurora chat music preview QA

Run the manual scenarios against [PR #5947](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5947) or a build containing it. The Launcher runs Aurora's offline Demo, which uses example accounts and conversations. Public music artwork and players still need network access.

## Prerequisites

Use PowerShell 7 (`pwsh`) on Windows, macOS or desktop Linux. For automated tests or to build from source, use the checkout's normal Rust and platform dependencies. For a prebuilt Viewer, use `-Viewer` with the executable path. On macOS, specify the executable inside the app bundle's `Contents/MacOS` directory. Set `-Repo` to the source checkout when testing a development binary that needs checkout-relative resources.

```text
pwsh -NoProfile -File ./music-qa.ps1 -Mode menu -Repo "/path/to/Aurora-Viewer"
pwsh -NoProfile -File ./music-qa.ps1 -Mode list
pwsh -NoProfile -File ./music-qa.ps1 -Mode demo -Case apple-track -Repo "/path/to/Aurora-Viewer"
pwsh -NoProfile -File ./music-qa.ps1 -Mode demo -Case spotify-track -Viewer "/path/to/viewer-executable"
pwsh -NoProfile -File ./music-qa.ps1 -Mode auto -Case scroll -Repo "/path/to/Aurora-Viewer"
pwsh -NoProfile -File ./music-qa.ps1 -Mode auto -Case all -Repo "/path/to/Aurora-Viewer"
```

Double-click `music-qa.cmd` on Windows to open the numbered menu. On macOS and Linux, run `sh ./music-qa.sh` from this directory. If asked for a path, enter a Viewer executable or source checkout for a Demo case. Automated cases require a source checkout. You can also provide the path up front with `-Repo` or `-Viewer`.

Use `-DryRun` to print the chosen command. Quit the Demo before starting the next case. For Apple Music and SoundCloud, the Demo shows several cards in one conversation. Choose the item listed for your case.

## Manual cases

| Case | What to do and what to expect |
| --- | --- |
| `spotify-track` | Use **Show details** to verify the ZARD title, credit and art without opening a player. Click Play to verify the inline preview. Try the provider's Play control if it needs an extra click. With **All links**, the card can show the details automatically. |
| `spotify-album` | Expand POP CUBE. Verify the track list and select a different track. |
| `spotify-playlist` | Expand the R&B playlist. Verify the current track indicator and use Next. |
| `spotify-web` | With Spotify closed, click the chat card's external-link icon or the link in the embed. Confirm the ordinary external-link prompt if shown. Verify the browser opens the catalog item without Aurora starting the Spotify app. |
| `apple-track` | Click **Show details** on the Dreams card and verify the title, art and Fleetwood Mac load while the player stays closed. Then open the player and use Apple's Play button. |
| `apple-album` | Expand 1989. Verify the track list and play a track. |
| `apple-playlist` | Expand Today’s Hits. Verify the playlist title, art and the editor when available, then play one item. |
| `youtube` | Open the standalone music track and verify that it uses the usual YouTube player. Then open the NCS playlist and verify playback, previous/next and automatic advance. |
| `suno` | In **Known sites**, use **Show details** on one card. Only that card should populate. Use **Always show details…** on another card to approve Suno, then confirm the song, Prime Drive album and Christmas playlist all show their details. Verify playback in the song widget. The provider's collection widget can show the track list and offer **Listen on Suno** for playback. |
| `soundcloud-track` | Open Poland. Verify the waveform and playback timer. |
| `soundcloud-set` | In **Known sites**, approve SoundCloud details once and verify Poland, Monstercat Uncaged Vol. 1 and Chill Music all populate. Open the compilation and the user playlist, then choose another track in each. Both collections use SoundCloud’s `/sets/` player. |
| `switch-player` | Open POP CUBE, scroll it out of view and click Play on 1989. Verify the new player stays in view and the previous audio stops. |
| `preview-privacy` | With **Known sites** and a fresh Demo, verify that Spotify, Apple Music, Suno and SoundCloud show generic cards. Click **Show details** on one card and verify its details load without opening a player. Repeat with **All links** to check that details can load automatically. YouTube Music uses the existing YouTube trust rule. |
| `provider-consent` | With **Known sites**, choose **Always show details…** on an Apple Music card. Cancel and verify the cards remain generic. Open it again and choose **Allow music details**. Verify the Apple Music track, album and playlist populate with the players closed. Remove Apple Music under **Preferences → Chat → Link previews → Automatic music details** and verify unopened cards need consent again. |

Record the OS and build revision, the case, the observed result and any provider message. Playback duration depends on the provider and account.

## Automated cases

`catalog` runs the music-module tests. `spotify-web`, `apple-catalog`, `privacy`, `provider-consent`, and `collections` run individual cases from that suite. The collections case covers Suno and SoundCloud provider consent, collection player URLs, and the existing YouTube path for a single track. `scroll` runs the chat player position regressions. `details` checks that Show details leaves the player closed and respects consent per card. `all` runs the catalog, scroll and details tests. These run without provider requests. The manual cases cover browser opening, actual streaming, and provider UI. The Demo keeps provider consent for its current session. Use a normal Viewer session to check that a choice survives a restart.
