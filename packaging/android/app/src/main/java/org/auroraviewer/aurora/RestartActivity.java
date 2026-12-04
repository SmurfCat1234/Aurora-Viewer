package org.auroraviewer.aurora;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

/**
 * Restarts the app (Preferences' "Restart now" after a new renderer choice).
 * It runs in a process of its own (":restart" in the manifest): it gives the
 * app's process time to close as on Quit, ends it if it is still there, then
 * launches the app again and ends its own process. It has no window.
 */
public class RestartActivity extends Activity {
    static final String EXTRA_PID = "org.auroraviewer.aurora.MAIN_PID";
    /** Time for the app to save and close before its process is ended. */
    private static final long CLOSE_WAIT_MS = 1500;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        final int mainPid = getIntent().getIntExtra(EXTRA_PID, -1);
        new Handler(Looper.getMainLooper()).postDelayed(() -> {
            if (mainPid > 0 && mainPid != android.os.Process.myPid()) {
                android.os.Process.killProcess(mainPid);
            }
            Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
            if (launch != null) {
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
                startActivity(launch);
            }
            finish();
            Runtime.getRuntime().exit(0);
        }, CLOSE_WAIT_MS);
    }
}
