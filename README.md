# Aurora Places performance reproduction for #5749

This kit is prepared for a future matched A/B run. **The log readers have been checked with actual Viewer output. The full runners and new combined fixture are still awaiting a matched run.** The existing Agni screenshots in the pull request are historical observations from builds with different optimization profiles. The PowerShell entry points target Windows. [The Python 3.9+ entry point](run_places_ab.py) supplies both automated offline pairs and guided Agni or offline runs for Linux and macOS, and also supports Windows.

## Windows one-click QA

Open [Run-5749-QA.cmd](Run-5749-QA.cmd) from Explorer. Paste the full path to each built Viewer executable when asked. The Windows offline runner uses Potato graphics, 1280 × 800 and a 120 FPS cap for both builds. It does not install or replace the Viewer.

| Choice | Builds needed | What runs |
| --- | --- | --- |
| 1. Quick Agni QA | Patched B only | Guided Landmarks jump with a closed reference and 30-second recovery |
| 2. Guided Agni A/B | Baseline A and patched B | The same Landmarks jump on both builds, with a new login for each |
| 3. Automated offline A/B | Baseline A and patched B | Stock offline History, Landmarks, Favorites and Inventory, one matched pair |
| 4. 300K Inventory stress A/B | Baseline A and patched B | Seed 300,000 items and apply one local item update every 1.5 seconds |

The guide records phase times, hashes, and numeric profiler samples. The jump also prompts for a manually observed thumbnail arrival time. Use **cached** if the relevant images were already visible, **absent** if none appeared, and **unknown** if you could not time it. Treat these as observations rather than extrapolated times. Guided runs also write `guided-summary.csv`, with per-phase medians and the highest sampled window p95, plus `guided-comparison.csv` for paired phases with at least three steady samples per build. Keep raw Agni logs private.

You can pass `-Reverse` to perform two opposite build orders, `-Scenario Full` for all guided tabs, or `-FullFixture` for offline binaries that both contain the fixture patch. Run record files contain unique IDs and are saved under `aurora-5749-results` next to the launcher.

## 1. Prepare a matched pair of Windows builds

For the current official PR, use **`d1c626c5211da67ecaff8ba66b8e1f54a3558988`** as A and **`9233586c3eb580586fc06f44398dfc2b5f01ff3e`** as B. For a separate thumbnail-only comparison use **`c4d72ceb2`** as A and **`97e8bec19`** as B on the local follow-up. These measure two different changes. Record exact hashes beside the results.

Use separate checkouts and the same Cargo profile, features, and toolchain for both. For example, in each checkout run `cargo build --locked -p aurora-viewer --bin aurora-viewer` with the default optimized Viewer build. If choosing `--features dlss`, give it to both builds and keep DLSS and frame generation off while measuring. Record the actual renderer and display settings. Keep the same resolution, window size, UI scale, VSync, and frame cap.

For the **large offline fixture**, apply [offline-places-fixture.patch](offline-places-fixture.patch) to **both** clean, disposable checkouts before compiling either. Run `git apply /path/to/offline-places-fixture.patch` from each checkout's root. It adds a demo-only opt-in with **2,385 seeded history entries, 4,030 distinct landmark assets at distinct simulated positions, and 2,238 favorite copies**. A favorite deliberately points to its matching landmark's asset, as it can on a real account. The baseline and patch use identical generated data, including the individual names, region IDs, and positions. Reusing a single destination for thousands of rows would underexercise the location lookups. A demo arrival can add one more History row. The demo uses a small simulated region set and synthetic parcel data, so it cannot reproduce the mix of map misses, thumbnails and replies of a live session. Existing matching binaries can run stock offline cases with `-StockDemo` or `--stock-demo`. Those runs have a large History fixture and small stock Landmarks and Favorites fixtures.

## 2. Automated offline A/B

Run the script in PowerShell with two local executables. Close any running Viewer first and leave the desktop idle during the run.

```powershell
.\Run-Offline-AB.ps1 -BaselineExe 'C:\viewer-A\target\debug\aurora-viewer.exe' -PatchedExe 'C:\viewer-B\target\debug\aurora-viewer.exe'
```

The script launches offline Demo mode, opens each scenario automatically, and uses a common 120 FPS cap. It runs independent **History**, **Landmarks**, **Favorites**, and **large Inventory** launches. Pair 1 runs **A → B**. Pair 2 reverses both build order and scenario order. For a shorter first pass, use `-Pairs 1`. Re-running creates a separate output directory with fresh log names.

On Linux or macOS, use executables built on that platform and the same options in both builds:

```sh
python3 run_places_ab.py offline --baseline /path/to/A/target/debug/aurora-viewer --patched /path/to/B/target/debug/aurora-viewer
```

On macOS, a packaged build can also use the actual binary under `Aurora Viewer.app/Contents/MacOS/`. Supply the executable path, quoted if it contains spaces. Run both builds in the same desktop session on the same machine. Use `--log-dir` if the logs are relocated, or `--pairs 1` for one pass. The scenarios, fixture, CSV measurements and build order match the PowerShell protocol. FPS can vary with the OS, renderer, hardware and compositor. Compare A and B within each platform.

Under `aurora-5749-results`, check these files:

| File | What it contains |
| --- | --- |
| `summary.csv` | Build and scenario status, medians of the final eight available one-second samples, highest reported per-window frame p95, highest individual frame time reported in the summaries, and highest sampled Places time. The per-window p95 maximum is a tail diagnostic. |
| `comparison.csv` | Baseline, patched, absolute delta, and percent change for completed pairs with both sides present. Positive FPS deltas and negative millisecond deltas are improvements. Percentages require a positive baseline. |
| `*-samples.csv` | Every parsed profiling window for the launch. Use the opening samples to inspect stalls and the tail for steady activity. |
| `*.png` | Offline captures for checking the visible tab, window sizing and list counts in both builds. |

The run supplies the combined demo fixture to Places cases only. The Inventory case uses its own stock large-inventory fixture. Review captions and fixture counters before accepting a pair. A timeout, missing sample, different view, or missing fixture marker leaves that pair inconclusive. If both viewers reach the FPS cap, compare `u_places`, `u_bars`, frame time, and opening spikes. The offline map does not replay the reporter's live map-reply traffic, so use the human protocol below to validate post-close toolbar recovery. The screenshot's historical 5 FPS is an observation, not a threshold for the offline run.

### Large Inventory controls

Start with **222,678 seeded items** for a workload close to the original large account. The UI total can be higher because it includes folders and other entries. Then use **300,000** for the separate mutation test. There is no proven minimum threshold. A higher count is useful for a scaling check once the same workload reproduces at 300,000. Use **400,000** or **600,000** as separate runs with the same count on A and B.

```powershell
.\Run-5749-QA.ps1 -Task OfflineAB -OfflineCase Inventory -InventoryItems 300000 -InventoryChurnMs 1500 -Reverse
```

Run the same command with `-InventoryChurnMs 0` as the steady control. The injected update changes one item's description through the local inventory update path. It measures local invalidation and frame stalls without requesting real AIS data. It does not simulate wear/unwear or deletion replies. To check #5749's sort-only optimization directly, use a guided offline Inventory run, keep the window open, switch the same sort columns on A and B, and compare the immediate `u_inventory` samples before adding any churn. Inspect both capture PNGs for the same view and counts before interpreting timing deltas.
## 3. Guided manual reproduction on Agni or offline

Use [Guide-Manual-Run.ps1](Guide-Manual-Run.ps1) with one Viewer at a time:

```powershell
.\Guide-Manual-Run.ps1 -ViewerExe 'C:\viewer-A\target\debug\aurora-viewer.exe' -Build A -Mode Agni -Order Forward
.\Guide-Manual-Run.ps1 -ViewerExe 'C:\viewer-B\target\debug\aurora-viewer.exe' -Build B -Mode Agni -Order Forward
```

Close each Viewer yourself before launching the next one. Repeat with **B first, then A**, using `-Order Reverse` on both passes. For an offline walkthrough, use `-Mode Offline` with the fixture-enabled builds and open the tabs yourself. Stock binaries can also use `-Mode Offline -StockDemo` for basic UI controls. The guided script leaves all login, window actions and inventory actions to you.

```sh
python3 run_places_ab.py manual --viewer /path/to/A/target/debug/aurora-viewer --build A --mode agni
python3 run_places_ab.py manual --viewer /path/to/B/target/debug/aurora-viewer --build B --mode agni
```

For the reverse run, add `--reverse` to both commands. Use `--mode offline` for a guided Demo session.

1. Wait for login, inventory sync and the scene to settle. Use the same account, scene, camera, resource monitor state, rendering settings and window focus. Record the three Places counts and the Inventory size separately.
2. Start with both windows closed for 15 seconds. Press **Alt+H** or use **World → Teleport history** to open **Places on History**. On macOS, try **Option+H** or use the menu if the shortcut is unavailable. If Places is already open, the command toggles it closed. Test **History** as the teleport history list, **Landmarks** as saved landmarks, and **Favorites** as favorited landmarks in the same window. Hold each tab for 15 seconds, then scroll once toward the end and stop. Close Places fully for **30 seconds** after each source.
3. With Places closed, run All Inventory, Recent, Worn, Favorites and Received separately. Close Inventory between tabs. Type `skip` to omit unneeded controls or `stop` to finish early and summarize the completed phases.
4. To check a burst of item arrivals, do a separate optional pass after the no-transfer comparison. Keep the same count and type of items, record the start and end of the transfer, and compare the same tab open versus closed. The script sends no transfer and makes no account changes.

At each prompt, press Enter, switch focus back to the Viewer and perform the requested action within the countdown. Leave the Viewer focused until the interval ends. The script saves UTC phase boundaries and a CSV of matching numeric profile samples. The `transition` label includes the prompt-to-action and focus-switch interval, so use it to find possible opening spikes and use steady samples to compare settled work. The original Viewer log stays in the local log directory.

## What to report

- Record A/B commit hashes, build settings, test order, GPU and renderer, FPS cap and list counts.
- Report each viewer's closed reference, open-window `u_places`, scrolling and first-opening spikes, and the 30-second post-close `u_bars` trace. Record the separate All Inventory `u_inventory` numbers.
- A convincing offline result is lower Places CPU time or smaller opening spikes in both build orders, with the same fixture and visible view. A convincing Agni result also shows post-close toolbar cost returning near its **own pre-open baseline**, with no prolonged slowdown. Report both numbers and any remaining stall even if the hypothesis does not hold.
- Share numeric CSVs and redacted screenshots only after checking them. Keep raw Agni logs private.

Project reports [Issue #5746](https://github.com/Aurora-Viewer/Aurora-Viewer/issues/5746) and [PR #5749](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5749).
