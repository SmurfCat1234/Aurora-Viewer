package org.auroraviewer.aurora;

import android.Manifest;
import android.app.ActivityManager;
import android.app.Dialog;
import android.app.NativeActivity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.ImageFormat;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import android.util.TypedValue;
import android.view.DisplayCutout;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import java.nio.ByteBuffer;
import java.util.Collections;
import java.util.List;

public class AuroraActivity extends NativeActivity {
    static {
        System.loadLibrary("aurora_viewer");
    }

    private static native void nativeOnGamepadAxis(float lx, float ly, float rx, float ry);
    private static native void nativeOnGamepadKey(int keyCode, boolean down);
    private static native boolean nativeOnBackPressed();
    private static native void nativeOnWindowInsets(int top, int bottom, int left, int right, int imeBottom);
    private static native void nativeOnPermissionsResult(int requestCode);
    private static native void nativeOnArCapability(boolean supported);
    private static native void nativeOnCameraPermissionResult(boolean granted);
    private static native void nativeOnCameraYuv(
            int width,
            int height,
            int rotationDeg,
            byte[] y,
            int yRowStride,
            byte[] u,
            byte[] v,
            int uvRowStride,
            int uvPixelStride);
    private static native void nativeOnArRotation(float fx, float fy, float fz, float ux, float uy, float uz);

    private static final int REQ_CAMERA_PERMISSION = 1002;
    private static final long MIN_AR_RAM_BYTES = 2500L * 1024L * 1024L;

    private HandlerThread arCameraThread;
    private Handler arCameraHandler;
    private CameraDevice arCameraDevice;
    private CameraCaptureSession arCaptureSession;
    private ImageReader arImageReader;
    private int arSensorOrientation;
    private boolean arCameraActive;
    private SensorManager arSensorManager;
    private SensorEventListener arSensorListener;
    private final float[] arRotMatrix = new float[9];
    private final float[] arRemappedMatrix = new float[9];
    private byte[] arYBytes;
    private byte[] arUBytes;
    private byte[] arVBytes;

    private Dialog loadingDialog;
    private FrameLayout loadingOverlay;
    private ProgressBar loadingProgressBar;
    private TextView loadingStatusView;
    private boolean backConsumedDown;
    private volatile boolean crashlyticsChecked;
    private volatile Object crashlytics;

    private Object getCrashlytics() {
        if (!crashlyticsChecked) {
            crashlyticsChecked = true;
            try {
                Class<?> cls = Class.forName("com.google.firebase.crashlytics.FirebaseCrashlytics");
                crashlytics = cls.getMethod("getInstance").invoke(null);
            } catch (Throwable ignored) {
                crashlytics = null;
            }
        }
        return crashlytics;
    }

    public void crashlyticsLog(String message) {
        Object instance = getCrashlytics();
        if (instance == null || message == null) {
            return;
        }
        try {
            instance.getClass().getMethod("log", String.class).invoke(instance, message);
        } catch (Throwable ignored) {
        }
    }

    public void crashlyticsSetKey(String key, String value) {
        Object instance = getCrashlytics();
        if (instance == null || key == null || value == null) {
            return;
        }
        try {
            instance.getClass().getMethod("setCustomKey", String.class, String.class).invoke(instance, key, value);
        } catch (Throwable ignored) {
        }
    }

    public void crashlyticsRecordError(String message) {
        Object instance = getCrashlytics();
        if (instance == null || message == null) {
            return;
        }
        try {
            instance.getClass()
                    .getMethod("recordException", Throwable.class)
                    .invoke(instance, new RuntimeException(message));
        } catch (Throwable ignored) {
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }
        applyImmersiveFullscreen();
        installWindowInsetsBridge();
        showLoadingOverlay();
        crashlyticsSetKey("device_model", Build.MANUFACTURER + " " + Build.MODEL);
        crashlyticsSetKey("device_hardware", Build.HARDWARE + " / " + Build.BOARD);
        crashlyticsSetKey("android_sdk", String.valueOf(Build.VERSION.SDK_INT));
        crashlyticsLog("AuroraActivity.onCreate");
        nativeOnArCapability(isArCameraSupported());
    }

    private void installWindowInsetsBridge() {
        View decor = getWindow().getDecorView();
        decor.setOnApplyWindowInsetsListener((v, insets) -> {
            dispatchWindowInsets(insets);
            return v.onApplyWindowInsets(insets);
        });
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            decor.setWindowInsetsAnimationCallback(
                    new WindowInsetsAnimation.Callback(
                            WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                        @Override
                        public WindowInsets onProgress(
                                WindowInsets insets,
                                List<WindowInsetsAnimation> runningAnimations) {
                            dispatchWindowInsets(insets);
                            return insets;
                        }
                    });
        }
        decor.requestApplyInsets();
    }

    @SuppressWarnings("deprecation")
    private void dispatchWindowInsets(WindowInsets insets) {
        if (insets == null) {
            return;
        }
        int top = 0;
        int bottom = 0;
        int left = 0;
        int right = 0;
        int imeBottom = 0;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Insets safe = insets.getInsets(
                    WindowInsets.Type.displayCutout() | WindowInsets.Type.systemBars());
            top = safe.top;
            bottom = safe.bottom;
            left = safe.left;
            right = safe.right;
            imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
        } else {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                DisplayCutout cutout = insets.getDisplayCutout();
                if (cutout != null) {
                    top = cutout.getSafeInsetTop();
                    bottom = cutout.getSafeInsetBottom();
                    left = cutout.getSafeInsetLeft();
                    right = cutout.getSafeInsetRight();
                }
            }
            int sysBottom = insets.getSystemWindowInsetBottom();
            int stableBottom = insets.getStableInsetBottom();
            if (sysBottom > stableBottom) {
                imeBottom = sysBottom;
            }
        }
        nativeOnWindowInsets(top, bottom, left, right, imeBottom);
    }

    public void showSoftKeyboard() {
        runOnUiThread(() -> {
            View decor = getWindow().getDecorView();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                WindowInsetsController controller = getWindow().getInsetsController();
                if (controller != null) {
                    controller.show(WindowInsets.Type.ime());
                    return;
                }
            }
            InputMethodManager imm =
                    (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.showSoftInput(decor, InputMethodManager.SHOW_IMPLICIT);
            }
        });
    }

    public void hideSoftKeyboard() {
        runOnUiThread(() -> {
            View decor = getWindow().getDecorView();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                WindowInsetsController controller = getWindow().getInsetsController();
                if (controller != null) {
                    controller.hide(WindowInsets.Type.ime());
                }
            } else {
                InputMethodManager imm =
                        (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.hideSoftInputFromWindow(decor.getWindowToken(), 0);
                }
            }
            applyImmersiveFullscreen();
        });
    }

    public void performHapticFeedback(int kind) {
        runOnUiThread(() -> {
            View decor = getWindow().getDecorView();
            int flag;
            if (kind == 1) {
                flag = HapticFeedbackConstants.LONG_PRESS;
            } else if (kind == 2 && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                flag = HapticFeedbackConstants.CONFIRM;
            } else {
                flag = HapticFeedbackConstants.VIRTUAL_KEY;
            }
            decor.performHapticFeedback(flag);
        });
    }

    private int dp(int value) {
        return Math.round(TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics()));
    }

    private void showLoadingOverlay() {
        if (loadingOverlay != null) {
            return;
        }
        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.parseColor("#0E131F"));
        root.setElevation(100f);
        root.setZ(100f);
        root.setClickable(true);
        root.setFocusable(false);

        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER_HORIZONTAL);

        ImageView logo = new ImageView(this);
        int iconRes = getApplicationInfo().icon;
        logo.setImageResource(iconRes != 0 ? iconRes : R.mipmap.ic_launcher);
        LinearLayout.LayoutParams logoParams = new LinearLayout.LayoutParams(dp(96), dp(96));
        logoParams.bottomMargin = dp(16);
        column.addView(logo, logoParams);

        TextView title = new TextView(this);
        title.setText(R.string.app_name);
        title.setTextColor(Color.parseColor("#F2F5FA"));
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        LinearLayout.LayoutParams titleParams = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleParams.bottomMargin = dp(20);
        column.addView(title, titleParams);

        ProgressBar progressBar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        progressBar.setIndeterminate(false);
        progressBar.setMax(100);
        progressBar.setProgress(3);
        progressBar.setProgressTintList(android.content.res.ColorStateList.valueOf(Color.parseColor("#7C6BF5")));
        progressBar.setProgressBackgroundTintList(android.content.res.ColorStateList.valueOf(Color.parseColor("#242C40")));
        LinearLayout.LayoutParams progressParams = new LinearLayout.LayoutParams(dp(240), dp(8));
        progressParams.bottomMargin = dp(12);
        column.addView(progressBar, progressParams);
        loadingProgressBar = progressBar;

        TextView status = new TextView(this);
        status.setText(R.string.loading_status);
        status.setTextColor(Color.parseColor("#9BA8C2"));
        status.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        column.addView(status, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        loadingStatusView = status;

        FrameLayout.LayoutParams centerParams = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER);
        root.addView(column, centerParams);

        Dialog dialog = new Dialog(this, android.R.style.Theme_Black_NoTitleBar_Fullscreen);
        dialog.setCancelable(false);
        if (dialog.getWindow() != null) {
            // Keep the dialog touchable so touches during native startup are
            // absorbed by the responsive UI thread rather than queuing into
            // NativeActivity's AInputQueue (which causes a 5 s ANR on slow GPUs).
            dialog.getWindow().addFlags(
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                            | WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                WindowManager.LayoutParams dlp = dialog.getWindow().getAttributes();
                dlp.layoutInDisplayCutoutMode =
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                dialog.getWindow().setAttributes(dlp);
            }
        }
        dialog.setContentView(root, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        dialog.show();
        loadingDialog = dialog;
        loadingOverlay = root;
    }

    public void updateLoadingProgress(final int percent, final String status) {
        runOnUiThread(() -> {
            if (loadingProgressBar != null) {
                loadingProgressBar.setProgress(Math.max(0, Math.min(100, percent)));
            }
            if (loadingStatusView != null && status != null && !status.isEmpty()) {
                loadingStatusView.setText(status);
            }
        });
    }

    public void hideLoadingOverlay() {
        runOnUiThread(() -> {
            final Dialog dialog = loadingDialog;
            final FrameLayout overlay = loadingOverlay;
            loadingDialog = null;
            loadingOverlay = null;
            loadingProgressBar = null;
            loadingStatusView = null;
            if (overlay == null) {
                if (dialog != null && dialog.isShowing()) {
                    dialog.dismiss();
                }
                return;
            }
            overlay.animate()
                    .alpha(0f)
                    .setDuration(250)
                    .withEndAction(() -> {
                        if (dialog != null && dialog.isShowing()) {
                            try {
                                dialog.dismiss();
                            } catch (IllegalArgumentException ignored) {
                            }
                        }
                    })
                    .start();
        });
    }

    @Override
    protected void onPause() {
        stopArCamera();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        stopArCamera();
        if (loadingDialog != null && loadingDialog.isShowing()) {
            try {
                loadingDialog.dismiss();
            } catch (IllegalArgumentException ignored) {
            }
        }
        loadingDialog = null;
        super.onDestroy();
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_CAMERA_PERMISSION) {
            boolean granted = grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED;
            nativeOnCameraPermissionResult(granted);
            if (granted) {
                startArCamera();
            }
            return;
        }
        nativeOnPermissionsResult(requestCode);
    }

    public boolean isArCameraSupported() {
        PackageManager pm = getPackageManager();
        if (pm == null || !pm.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
            return false;
        }
        ActivityManager am = (ActivityManager) getSystemService(Context.ACTIVITY_SERVICE);
        if (am != null) {
            if (am.isLowRamDevice()) {
                return false;
            }
            ActivityManager.MemoryInfo mi = new ActivityManager.MemoryInfo();
            am.getMemoryInfo(mi);
            if (mi.totalMem > 0 && mi.totalMem < MIN_AR_RAM_BYTES) {
                return false;
            }
        }
        SensorManager sm = (SensorManager) getSystemService(Context.SENSOR_SERVICE);
        if (sm == null) {
            return false;
        }
        boolean hasRotation = sm.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) != null
                || sm.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR) != null;
        if (!hasRotation) {
            return false;
        }
        CameraManager cm = (CameraManager) getSystemService(Context.CAMERA_SERVICE);
        if (cm == null) {
            return false;
        }
        try {
            return cm.getCameraIdList().length > 0;
        } catch (CameraAccessException e) {
            return false;
        }
    }

    public void startArCamera() {
        runOnUiThread(() -> {
            if (!isArCameraSupported()) {
                android.util.Log.w("AuroraArCamera", "AR not supported on this device");
                nativeOnArCapability(false);
                return;
            }
            if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
                android.util.Log.i("AuroraArCamera", "Requesting CAMERA permission");
                requestPermissions(new String[]{Manifest.permission.CAMERA}, REQ_CAMERA_PERMISSION);
                return;
            }
            if (arCameraActive) {
                return;
            }
            android.util.Log.i("AuroraArCamera", "Starting AR camera & sensors");
            arCameraActive = true;
            startArSensors();
            openArCameraDevice();
        });
    }

    public void stopArCamera() {
        runOnUiThread(() -> {
            arCameraActive = false;
            stopArSensors();
            if (arCaptureSession != null) {
                try {
                    arCaptureSession.close();
                } catch (Exception ignored) {
                }
                arCaptureSession = null;
            }
            if (arCameraDevice != null) {
                try {
                    arCameraDevice.close();
                } catch (Exception ignored) {
                }
                arCameraDevice = null;
            }
            if (arImageReader != null) {
                try {
                    arImageReader.close();
                } catch (Exception ignored) {
                }
                arImageReader = null;
            }
            if (arCameraThread != null) {
                arCameraThread.quitSafely();
                arCameraThread = null;
                arCameraHandler = null;
            }
        });
    }

    private void startArSensors() {
        if (arSensorManager == null) {
            arSensorManager = (SensorManager) getSystemService(Context.SENSOR_SERVICE);
        }
        if (arSensorManager == null || arSensorListener != null) {
            return;
        }
        Sensor sensor = arSensorManager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR);
        if (sensor == null) {
            sensor = arSensorManager.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR);
        }
        if (sensor == null) {
            return;
        }
        arSensorListener = new SensorEventListener() {
            @Override
            public void onSensorChanged(SensorEvent event) {
                if (!arCameraActive) {
                    return;
                }
                SensorManager.getRotationMatrixFromVector(arRotMatrix, event.values);
                int rotation = getDisplayRotation();
                int axisX = SensorManager.AXIS_X;
                int axisY = SensorManager.AXIS_Y;
                switch (rotation) {
                    case Surface.ROTATION_90:
                        axisX = SensorManager.AXIS_Y;
                        axisY = SensorManager.AXIS_MINUS_X;
                        break;
                    case Surface.ROTATION_180:
                        axisX = SensorManager.AXIS_MINUS_X;
                        axisY = SensorManager.AXIS_MINUS_Y;
                        break;
                    case Surface.ROTATION_270:
                        axisX = SensorManager.AXIS_MINUS_Y;
                        axisY = SensorManager.AXIS_X;
                        break;
                    default:
                        break;
                }
                SensorManager.remapCoordinateSystem(arRotMatrix, axisX, axisY, arRemappedMatrix);
                // Camera looks along -Z in Android remapped coordinates, up is +Y.
                float fx = -arRemappedMatrix[2];
                float fy = -arRemappedMatrix[5];
                float fz = -arRemappedMatrix[8];
                float ux = arRemappedMatrix[1];
                float uy = arRemappedMatrix[4];
                float uz = arRemappedMatrix[7];
                nativeOnArRotation(fx, fy, fz, ux, uy, uz);
            }

            @Override
            public void onAccuracyChanged(Sensor sensor, int accuracy) {
            }
        };
        arSensorManager.registerListener(arSensorListener, sensor, SensorManager.SENSOR_DELAY_GAME);
    }

    private void stopArSensors() {
        if (arSensorManager != null && arSensorListener != null) {
            arSensorManager.unregisterListener(arSensorListener);
        }
        arSensorListener = null;
    }

    @SuppressWarnings("deprecation")
    private int getDisplayRotation() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && getDisplay() != null) {
            return getDisplay().getRotation();
        }
        WindowManager wm = (WindowManager) getSystemService(Context.WINDOW_SERVICE);
        return wm != null && wm.getDefaultDisplay() != null
                ? wm.getDefaultDisplay().getRotation()
                : Surface.ROTATION_0;
    }

    private int computeCameraToDisplayRotationDeg() {
        int displayDeg;
        switch (getDisplayRotation()) {
            case Surface.ROTATION_90:
                displayDeg = 90;
                break;
            case Surface.ROTATION_180:
                displayDeg = 180;
                break;
            case Surface.ROTATION_270:
                displayDeg = 270;
                break;
            default:
                displayDeg = 0;
                break;
        }
        return (arSensorOrientation - displayDeg + 360) % 360;
    }

    private void openArCameraDevice() {
        CameraManager cm = (CameraManager) getSystemService(Context.CAMERA_SERVICE);
        if (cm == null) {
            arCameraActive = false;
            return;
        }
        try {
            String chosenId = null;
            for (String id : cm.getCameraIdList()) {
                CameraCharacteristics chars = cm.getCameraCharacteristics(id);
                Integer facing = chars.get(CameraCharacteristics.LENS_FACING);
                if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) {
                    chosenId = id;
                    break;
                }
                if (chosenId == null) {
                    chosenId = id;
                }
            }
            if (chosenId == null) {
                arCameraActive = false;
                return;
            }
            CameraCharacteristics chars = cm.getCameraCharacteristics(chosenId);
            Integer sensorOrient = chars.get(CameraCharacteristics.SENSOR_ORIENTATION);
            arSensorOrientation = sensorOrient != null ? sensorOrient : 90;
            StreamConfigurationMap map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            Size chosenSize = new Size(1280, 720);
            if (map != null) {
                Size[] sizes = map.getOutputSizes(ImageFormat.YUV_420_888);
                if (sizes != null && sizes.length > 0) {
                    Size best = null;
                    for (Size s : sizes) {
                        if (s.getWidth() <= 1280 && s.getHeight() <= 960) {
                            if (best == null || (s.getWidth() * s.getHeight() > best.getWidth() * best.getHeight())) {
                                best = s;
                            }
                        }
                    }
                    if (best != null) {
                        chosenSize = best;
                    } else {
                        chosenSize = sizes[sizes.length - 1];
                    }
                }
            }
            arCameraThread = new HandlerThread("AuroraArCamera");
            arCameraThread.start();
            arCameraHandler = new Handler(arCameraThread.getLooper());
            arImageReader = ImageReader.newInstance(chosenSize.getWidth(), chosenSize.getHeight(), ImageFormat.YUV_420_888, 2);
            arImageReader.setOnImageAvailableListener(reader -> {
                Image image = null;
                try {
                    image = reader.acquireLatestImage();
                    if (image == null || !arCameraActive) {
                        return;
                    }
                    Image.Plane[] planes = image.getPlanes();
                    if (planes.length < 3) {
                        return;
                    }
                    ByteBuffer yBuf = planes[0].getBuffer();
                    ByteBuffer uBuf = planes[1].getBuffer();
                    ByteBuffer vBuf = planes[2].getBuffer();
                    int yLen = yBuf.remaining();
                    int uLen = uBuf.remaining();
                    int vLen = vBuf.remaining();
                    if (arYBytes == null || arYBytes.length != yLen) {
                        arYBytes = new byte[yLen];
                    }
                    if (arUBytes == null || arUBytes.length != uLen) {
                        arUBytes = new byte[uLen];
                    }
                    if (arVBytes == null || arVBytes.length != vLen) {
                        arVBytes = new byte[vLen];
                    }
                    yBuf.get(arYBytes);
                    uBuf.get(arUBytes);
                    vBuf.get(arVBytes);
                    nativeOnCameraYuv(
                            image.getWidth(),
                            image.getHeight(),
                            computeCameraToDisplayRotationDeg(),
                            arYBytes,
                            planes[0].getRowStride(),
                            arUBytes,
                            arVBytes,
                            planes[1].getRowStride(),
                            planes[1].getPixelStride());
                } catch (Exception ignored) {
                } finally {
                    if (image != null) {
                        image.close();
                    }
                }
            }, arCameraHandler);
            cm.openCamera(chosenId, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice camera) {
                    if (!arCameraActive) {
                        camera.close();
                        return;
                    }
                    arCameraDevice = camera;
                    try {
                        Surface target = arImageReader.getSurface();
                        CaptureRequest.Builder req = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                        req.addTarget(target);
                        req.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
                        camera.createCaptureSession(Collections.singletonList(target), new CameraCaptureSession.StateCallback() {
                            @Override
                            public void onConfigured(CameraCaptureSession session) {
                                if (!arCameraActive || arCameraDevice == null) {
                                    session.close();
                                    return;
                                }
                                arCaptureSession = session;
                                try {
                                    session.setRepeatingRequest(req.build(), null, arCameraHandler);
                                } catch (CameraAccessException ignored) {
                                }
                            }

                            @Override
                            public void onConfigureFailed(CameraCaptureSession session) {
                                arCameraActive = false;
                            }
                        }, arCameraHandler);
                    } catch (CameraAccessException e) {
                        arCameraActive = false;
                    }
                }

                @Override
                public void onDisconnected(CameraDevice camera) {
                    camera.close();
                    arCameraDevice = null;
                    arCameraActive = false;
                }

                @Override
                public void onError(CameraDevice camera, int error) {
                    camera.close();
                    arCameraDevice = null;
                    arCameraActive = false;
                }
            }, arCameraHandler);
        } catch (CameraAccessException | SecurityException e) {
            arCameraActive = false;
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            applyImmersiveFullscreen();
        }
    }

    @SuppressWarnings("deprecation")
    private void applyImmersiveFullscreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                controller.hide(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                controller.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            }
        } else {
            View decor = getWindow().getDecorView();
            decor.setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                            | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_FULLSCREEN);
        }
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        int source = event.getSource();
        if ((source & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                || (source & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD) {
            if (event.getAction() == MotionEvent.ACTION_MOVE) {
                float lx = event.getAxisValue(MotionEvent.AXIS_X);
                float ly = event.getAxisValue(MotionEvent.AXIS_Y);
                float hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X);
                float hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y);
                if (Math.abs(lx) < 0.05f && Math.abs(hatX) > 0.1f) {
                    lx = hatX;
                }
                if (Math.abs(ly) < 0.05f && Math.abs(hatY) > 0.1f) {
                    ly = hatY;
                }
                float rx = event.getAxisValue(MotionEvent.AXIS_Z);
                float ry = event.getAxisValue(MotionEvent.AXIS_RZ);
                if (Math.abs(rx) < 0.05f) {
                    rx = event.getAxisValue(MotionEvent.AXIS_RX);
                }
                if (Math.abs(ry) < 0.05f) {
                    ry = event.getAxisValue(MotionEvent.AXIS_RY);
                }
                nativeOnGamepadAxis(lx, ly, rx, ry);
                return true;
            }
        }
        return super.onGenericMotionEvent(event);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        int keyCode = event.getKeyCode();
        if (keyCode == KeyEvent.KEYCODE_BACK) {
            int action = event.getAction();
            if (action == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0) {
                backConsumedDown = nativeOnBackPressed();
                if (backConsumedDown) {
                    return true;
                }
            } else if (action == KeyEvent.ACTION_UP && backConsumedDown) {
                backConsumedDown = false;
                return true;
            }
        }
        int source = event.getSource();
        boolean isGamepadOrDpad = (source & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (source & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                || (source & InputDevice.SOURCE_DPAD) == InputDevice.SOURCE_DPAD
                || KeyEvent.isGamepadButton(keyCode)
                || keyCode == KeyEvent.KEYCODE_DPAD_UP
                || keyCode == KeyEvent.KEYCODE_DPAD_DOWN
                || keyCode == KeyEvent.KEYCODE_DPAD_LEFT
                || keyCode == KeyEvent.KEYCODE_DPAD_RIGHT
                || keyCode == KeyEvent.KEYCODE_DPAD_CENTER;
        if (isGamepadOrDpad) {
            int action = event.getAction();
            if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
                nativeOnGamepadKey(keyCode, action == KeyEvent.ACTION_DOWN);
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }
}
