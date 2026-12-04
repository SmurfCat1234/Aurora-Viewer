# Aurora Places performance reproduction for #5749

This kit is prepared for a future matched A/B run. **The scripts and the new combined fixture have not been run.** The existing Agni screenshots in the pull request are historical observations from builds with different optimization profiles.

## 1. Prepare a matched pair of Windows builds

Use official main **`13d2c22aaf5a4729c94a036e49bef8207c339ff1`** as baseline A and PR head **`cadbcefa6631f6412069d41a4db31a4dd777b00e`** as patched B. These hold the main revision, including #5741, constant and isolate the UI changes in #5749. If reviewing a later PR head, use that head and its agreed baseline instead and record both hashes.

Use separate checkouts and the same Cargo profile, features, and toolchain for both. For example, in each checkout run `cargo build --locked -p aurora-viewer --bin aurora-viewer` with the default optimized Viewer build. If choosing `--features dlss`, give it to both builds and keep DLSS and frame generation off while measuring. Record the actual renderer and display settings. Keep the same resolution, window size, UI scale, VSync, and frame cap.

For the **large offline fixture**, apply [offline-places-fixture.patch](offline-places-fixture.patch) to **both** clean, disposable checkouts before compiling either. Run `git apply /path/to/offline-places-fixture.patch` from each checkout's root. It adds a demo-only opt-in with **2,385 seeded history entries, 4,030 landmarks and 2,238 favorite copies**. A demo arrival can add one more History row. Nothing in the PR source needs to be changed for a live Agni comparison. Existing matching binaries can run the stock offline cases with `-StockDemo`; those runs have a large History fixture and small stock Landmarks and Favorites fixtures.

## 2. Automated offline A/B

Run the script in PowerShell with two local executables. Close any running Viewer first and leave the desktop idle during the run.

```powershell
.\Run-Offline-AB.ps1 -BaselineExe 'C:\viewer-A\target\debug\aurora-viewer.exe' -PatchedExe 'C:\viewer-B\target\debug\aurora-viewer.exe'
```

The script launches offline Demo mode, opens each scenario automatically, and uses a common 120 FPS cap. It runs independent **History**, **Landmarks**, **Favorites**, and **large Inventory** launches. Pair 1 runs **A → B**. Pair 2 reverses both build order and scenario order. For a shorter first pass, use `-Pairs 1`. Re-running creates a separate output directory with fresh log names.

Under `aurora-5749-results`, check these files:

| File | What it contains |
| --- | --- |
| `summary.csv` | Build and scenario status, medians of the final eight available one-second samples, highest reported per-window frame p95, highest individual frame time reported in the summaries, and highest sampled Places time. The per-window p95 maximum is a tail diagnostic. |
| `comparison.csv` | Baseline, patched, absolute delta, and percent change for completed pairs with both sides present. Positive FPS deltas and negative millisecond deltas are improvements. Percentages require a positive baseline. |
| `*-samples.csv` | Every parsed profiling window for the launch. Use the opening samples to inspect stalls and the tail for steady activity. |
| `*.png` | Offline captures for checking the visible tab, window sizing and list counts in both builds. |

The run supplies the combined demo fixture to Places cases only. The Inventory case uses its own stock large-inventory fixture. Review captions and fixture counters before accepting a pair. A timeout, missing sample, different view, or missing fixture marker leaves that pair inconclusive. If both viewers reach the FPS cap, compare `u_places`, `u_bars`, frame time, and opening spikes. The offline map does not replay the reporter's live map-reply traffic, so use the human protocol below to validate post-close toolbar recovery. The screenshot's historical 5 FPS is an observation, not a threshold for the offline run.

## 3. Guided manual reproduction on Agni or offline

Use [Guide-Manual-Run.ps1](Guide-Manual-Run.ps1) with one Viewer at a time:

```powershell
.\Guide-Manual-Run.ps1 -ViewerExe 'C:\viewer-A\target\debug\aurora-viewer.exe' -Build A -Mode Agni -Order Forward
.\Guide-Manual-Run.ps1 -ViewerExe 'C:\viewer-B\target\debug\aurora-viewer.exe' -Build B -Mode Agni -Order Forward
```

Close each Viewer yourself before launching the next one. Repeat with **B first, then A**, using `-Order Reverse` on both passes. For an offline walkthrough, use `-Mode Offline` with the fixture-enabled builds and open the tabs yourself. Stock binaries can also use `-Mode Offline -StockDemo` for basic UI controls. The guided script leaves all login, window actions and inventory actions to you.

1. Wait for login, inventory sync and the scene to settle. Use the same account, scene, camera, resource monitor state, rendering settings and window focus. Record the three Places counts and the Inventory size separately.
2. Start with both windows closed for 15 seconds. Open Places on History, wait 15 seconds, then scroll once toward the end and stop. After each source, close Places fully for **30 seconds**. Repeat for Landmarks and Favorites in the order prompted.
3. With Places closed, run All Inventory, Recent, Worn, Favorites and Received separately. Close Inventory between tabs. Type `skip` to omit unneeded controls or `stop` to finish early and summarize the completed phases.
4. To check a burst of item arrivals, do a separate optional pass after the no-transfer comparison. Keep the same count and type of items, record the start and end of the transfer, and compare the same tab open versus closed. The script sends no transfer and makes no account changes.

At each prompt, press Enter, switch focus back to the Viewer and perform the requested action within the countdown. Leave the Viewer focused until the interval ends. The script saves UTC phase boundaries and a CSV of matching numeric profile samples. The `transition` label includes the prompt-to-action and focus-switch interval, so use it to find possible opening spikes and use steady samples to compare settled work. The original Viewer log stays in the local log directory.

## What to report

- Record A/B commit hashes, build settings, test order, GPU and renderer, FPS cap and list counts.
- Report each viewer's closed reference, open-window `u_places`, scrolling and first-opening spikes, and the 30-second post-close `u_bars` trace. Record the separate All Inventory `u_inventory` numbers.
- A convincing offline result is lower Places CPU time or smaller opening spikes in both build orders, with the same fixture and visible view. A convincing Agni result also shows post-close toolbar cost returning near its **own pre-open baseline**, with no prolonged slowdown. Report both numbers and any remaining stall even if the hypothesis does not hold.
- Share numeric CSVs and redacted screenshots only after checking them. Keep raw Agni logs private.

Project reports [Issue #5746](https://github.com/Aurora-Viewer/Aurora-Viewer/issues/5746) and [PR #5749](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5749).
