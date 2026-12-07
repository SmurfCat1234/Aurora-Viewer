# Aurora #5045 chat media QA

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

The same options work on each platform. Use `-List` to list case IDs, `-CaseId imgur` to open only Imgur, or `-Source /path/to/checkout -Test all` to run the focused offline tests against a source checkout. `-Viewer` and `-Source` can also be set through `AURORA_VIEWER` and `AURORA_SOURCE`. Closing a demo case returns to the menu.

## What to record

- Record the Viewer revision and OS for each result.
- For playback, check that the picture advances and test audio on an item with a known audio track. Record provider errors separately from card failures and keep the original link in view.
- For `imgur`, hover the card to save an eligible video. Check that the chosen filename is available after completion and that an existing destination is preserved. Test picture-only and missing-item examples separately.
- For `tiktok`, select **Show** when offered, load the player and click the provider's Play control. If the poster stays static, compare with the original link in the system browser.
- For unknown hosts under **Known sites**, check that the **Show** prompt states the connection impact. Use **Preferences → Protections → Trusted sites** to test an explicit trust decision. The demo retains its own settings.
- For direct extensionless samples, configure the stated host in **Picture sites** before grading content-type discovery. Ordinary HTML should stay a link.

The public menu contains the public media cases and intentional missing-item regressions. The `maturity` and `preview-ui` test suites cover account eligibility, confirmed content rating, and removal of open age-restricted previews with synthetic test inputs.
