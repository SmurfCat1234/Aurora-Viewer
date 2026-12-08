# Aurora #5045 chat media QA

## Quick check

Paste one URL from [public-samples.txt](public-samples.txt) into Conversations on a build of the PR and select **Show** if requested. Start with Streamable for playback, Imgur for saving, and TikTok for the original-post fallback. The file uses one URL per line, so selected lines can be copied into chat together.

To use the same quick check in a demo session without a grid login, extract the QA ZIP next to your preferred working folder and run one command. The commands require PowerShell 7 and an existing Viewer build with its media plugins.

- Windows `media-qa.cmd -Quick -Viewer "C:\path\to\aurora-viewer.exe"`
- macOS or Linux `sh ./media-qa.sh -Quick -Viewer "/path/to/Aurora Viewer.app"` (use the executable path on Linux)

The quick menu also includes a Reddit text post and an animated GIPHY sample. Remove `-Quick` to browse all cases. Report the case ID, Viewer revision, operating system, and whether the card, playback, sound, or source link worked.

These launchers exercise the Conversations demo and the focused Rust regression suites. They use PowerShell 7 on Windows, macOS, and Linux. The demo uses an offline grid session and makes real network requests to the selected public provider after preview permission. It needs a Viewer build of PR #5045 with the normal media plugins available. Some providers still require a click inside the player, show ads, or restrict playback by region or account.

## Start the numbered menu

Windows PowerShell:

```powershell
.\media-qa.cmd -Viewer 'C:\path\to\aurora-viewer.exe'
.\media-qa.cmd -Source 'C:\path\to\aurora-viewer' -Test all
```

macOS:

```sh
sh ./media-qa.sh -Viewer '/Applications/Aurora Viewer.app'
```

Linux:

```sh
sh ./media-qa.sh -Viewer "$PWD/target/debug/aurora-viewer"
```

The same options work on each platform. Use `-List` to list case IDs and `-CaseId imgur` to open only Imgur. `-Viewer` and `-Source` can also be set through `AURORA_VIEWER` and `AURORA_SOURCE`. Closing a demo case returns to the menu.

## Run without internet access

With the locked Cargo dependencies already cached, use `media-qa.cmd -Source C:\path\to\aurora-viewer -Offline` on Windows, or `sh ./media-qa.sh -Source /path/to/aurora-viewer -Offline` on macOS and Linux. This runs the media, preview UI, maturity, and trust suites with Cargo's offline mode. Pass `-Test media`, `-Test preview-ui`, `-Test maturity`, or `-Test trust` to select one suite. The fixtures cover routing, local HTTP responses, download interruption and an existing destination, and the consent and rating gates. Public provider playback is available through the Demo menu and requires access to the selected provider. Neither mode requires a grid login.

## What to record

- Record the Viewer revision and OS for each result.
- For playback, check that the picture advances and test audio on an item with a known audio track. Record provider errors separately from card failures and keep the original link in view.
- For `imgur`, hover the card to save an eligible video. Check that the chosen filename is available after completion and that an existing destination is preserved. Test picture-only and missing-item examples separately.
- For `tiktok`, select **Show** when offered, load the player and click the provider's Play control. If it reports a playback error, use **Open in the browser** below the player and verify that the same post opens. The Windows sample reproduced a `3001` error in the embedded player. Its original post played in Edge.
- For unknown hosts under **Known sites**, check that the **Show** prompt states the connection impact. Use **Preferences → Protections → Trusted sites** to test an explicit trust decision. The demo retains its own settings.
- For direct extensionless samples, configure the stated host in **Picture sites** before grading content-type discovery. Ordinary HTML should stay a link.

The public menu contains the public media cases and intentional missing-item regressions. The `maturity` and `preview-ui` test suites cover account eligibility, confirmed content rating, and removal of open age-restricted previews with synthetic test inputs.
