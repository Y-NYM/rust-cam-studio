package cam.dazz.rust.tests;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.Intent;
import android.hardware.camera2.*;
import android.hardware.camera2.params.MeteringRectangle;
import android.os.Bundle;
import android.os.Handler;
import android.os.SystemClock;
import android.util.Log;
import android.util.Range;
import android.util.Rational;
import java.io.File;
import java.io.FileWriter;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Locale;
import java.util.concurrent.Callable;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/** Run with CAMERA granted and a stationary, lit scene on each available camera. */
public final class CameraControlsInstrumentation extends Instrumentation {
    private Activity app;
    private Handler camera, gpu;
    private Object engine;
    private String lens;
    private final Bundle result = new Bundle();
    private final StringBuilder report = new StringBuilder();

    @Override public void onCreate(Bundle args) { super.onCreate(args); start(); }
    private static void check(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }
    private static Object field(Object instance, String name) throws Exception {
        Field f = instance.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(instance);
    }
    private static <T> T on(Handler h, Callable<T> work) throws Exception {
        FutureTask<T> task = new FutureTask<>(work);
        check(h.post(task), "Handler stopped");
        return task.get(6, TimeUnit.SECONDS);
    }
    private void log(String message) {
        report.append(lens).append(" ").append(message).append('\n');
    }

    private void awaitEngine(Object previous) throws Exception {
        long deadline = SystemClock.elapsedRealtime() + 30000;
        while (SystemClock.elapsedRealtime() < deadline) {
            Object next = field(app, "engine");
            if (next != null && next != previous && field(app, "session") != null) {
                Handler nextGpu = (Handler)field(next, "handler");
                if (nextGpu != null && on(nextGpu, () -> field(next, "readback") != null)) {
                    engine = next;
                    gpu = nextGpu;
                    return;
                }
            }
            SystemClock.sleep(100);
        }
        throw new AssertionError("No preview for " + lens + ": " + field(app, "state"));
    }

    // Probe the same request builder as repeating preview without replacing the app's
    // repeating callback. A single IDLE request preserves the current 3A state.
    private TotalCaptureResult probe() throws Exception {
        CompletableFuture<TotalCaptureResult> seen = new CompletableFuture<>();
        on(camera, () -> {
            Method m = app.getClass().getDeclaredMethod("previewRequest");
            m.setAccessible(true);
            CaptureRequest request = ((CaptureRequest.Builder)m.invoke(app)).build();
            CameraCaptureSession session = (CameraCaptureSession)field(app, "session");
            session.capture(request, new CameraCaptureSession.CaptureCallback() {
                @Override public void onCaptureCompleted(CameraCaptureSession s, CaptureRequest r,
                                                         TotalCaptureResult value) {
                    seen.complete(value);
                }
                @Override public void onCaptureFailed(CameraCaptureSession s, CaptureRequest r,
                                                      CaptureFailure failure) {
                    seen.completeExceptionally(new AssertionError("Probe failed " + failure.getReason()));
                }
            }, camera);
            return null;
        });
        return seen.get(6, TimeUnit.SECONDS);
    }

    private double measure(float ev, CameraCharacteristics c) throws Exception {
        // Identity film isolates camera/exposure changes from grain, masks and animation.
        float[] film = new float[44];
        for (int i : new int[]{0,1,2,12,13,14,16,17,18,29}) film[i] = 1;
        float gain = (float)Math.pow(2, ev);
        film[43] = gain;
        app.getClass().getMethod("setFilm", float[].class, byte[][].class, float.class)
                .invoke(app, film, new byte[5][], 1f);
        waitForIdleSync();
        Rational step = c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP);
        Range<Integer> range = c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE);
        boolean capable = step != null && step.floatValue() > 0 && range != null
                && (range.getLower() < 0 || range.getUpper() > 0);
        int expected = capable ? range.clamp(Math.round((float)(Math.log(gain)
                / Math.log(2) / step.floatValue()))) : 0;
        int steps = on(camera, () -> (Integer)field(field(app, "exposure"), "steps"));
        check(steps == expected, "Expected " + expected + " sensor steps, got " + steps);
        float shader = on(gpu, () -> ((float[])field(engine, "film"))[43]);
        double hardwareEv = capable ? steps * step.floatValue() : 0;
        check(Math.abs(Math.pow(2, hardwareEv) * shader - gain) < .001, "Doubled or missing EV");

        TotalCaptureResult sample = probe();
        Integer requested = sample.getRequest().get(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION);
        Integer returned = sample.get(CaptureResult.CONTROL_AE_EXPOSURE_COMPENSATION);
        check((requested == null ? 0 : requested) == expected, "Request lost sensor compensation");
        if (capable) check(returned != null && returned == expected, "Camera reported " + returned
                + " steps for requested " + expected);
        SystemClock.sleep(1100); // Let the HAL settle before sampling the displayed preview.
        double[] luma = new double[7];
        long[] last = {-1};
        for (int i = 0; i < luma.length; i++) {
            long deadline = SystemClock.elapsedRealtime() + 4000;
            Double value;
            do {
                SystemClock.sleep(100);
                value = on(gpu, () -> {
                    long frame = (Long)field(engine, "lastPreview");
                    if (frame == last[0]) return null;
                    last[0] = frame;
                    ByteBuffer rgb = (ByteBuffer)field(engine, "readback");
                    double sum = 0;
                    int count = 0;
                    // One RGBA pixel per 17. glReadPixels always writes opaque sRGB.
                    for (int b = 0; b + 3 < rgb.capacity(); b += 68) {
                        sum += .2126 * (rgb.get(b) & 255) + .7152 * (rgb.get(b+1) & 255)
                                + .0722 * (rgb.get(b+2) & 255);
                        count++;
                    }
                    return sum / count;
                });
            } while (value == null && SystemClock.elapsedRealtime() < deadline);
            check(value != null, "Preview stopped updating");
            luma[i] = value;
        }
        Arrays.sort(luma);
        log(String.format(Locale.ROOT, "EV %+.1f: sensor %s/%s, GPU gain %.4f, luma %.2f [%.2f..%.2f]",
                ev, requested, returned, shader, luma[3], luma[0], luma[6]));
        return luma[3];
    }

    private void tap(CameraCharacteristics c) throws Exception {
        app.getClass().getMethod("focusAt", float.class, float.class).invoke(app, .28f, .68f);
        MeteringRectangle[] hold = on(camera, () -> (MeteringRectangle[])field(app, "tapRegions"));
        check(hold != null && hold.length == 1, "Missing tap metering rectangle");
        boolean hasAuto = false;
        for (int mode : c.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES))
            hasAuto |= mode == CaptureRequest.CONTROL_AF_MODE_AUTO;
        long first = -1, last = -1;
        for (int i = 0; i < 3; i++) {
            SystemClock.sleep(160);
            TotalCaptureResult sample = probe();
            CaptureRequest r = sample.getRequest();
            check(i == 0 || sample.getFrameNumber() > last + 1, "No repeating frames between focus probes");
            if (i == 0) first = sample.getFrameNumber();
            last = sample.getFrameNumber();
            check(r.get(CaptureRequest.CONTROL_AF_TRIGGER) == CaptureRequest.CONTROL_AF_TRIGGER_IDLE,
                    "Focus trigger repeated on preview");
            check(!Integer.valueOf(CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER_START)
                    .equals(r.get(CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER)), "Tap triggers preflash");
            if (hasAuto) check(r.get(CaptureRequest.CONTROL_AF_MODE) == CaptureRequest.CONTROL_AF_MODE_AUTO,
                    "Camera switched out of tap AF prematurely");
            if (c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF) > 0)
                check(Arrays.equals(hold, r.get(CaptureRequest.CONTROL_AF_REGIONS)), "AF region drift");
            if (c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE) > 0)
                check(Arrays.equals(hold, r.get(CaptureRequest.CONTROL_AE_REGIONS)), "AE region drift");
        }
        long until = SystemClock.elapsedRealtime() + 4800;
        while (on(camera, () -> field(app, "tapRegions") != null)) {
            check(SystemClock.elapsedRealtime() < until, "Tap hold did not end");
            SystemClock.sleep(100);
        }
        CaptureRequest r = probe().getRequest();
        check(!Arrays.equals(hold, r.get(CaptureRequest.CONTROL_AF_REGIONS))
                && !Arrays.equals(hold, r.get(CaptureRequest.CONTROL_AE_REGIONS)), "Tap region survived reset");
        log("focus rectangle " + hold[0] + " held across preview frames " + first + ".." + last
                + ", restored AF mode " + r.get(CaptureRequest.CONTROL_AF_MODE));
    }

    private void measureLens() throws Exception {
        CameraCharacteristics c = on(camera, () -> (CameraCharacteristics)field(app, "characteristics"));
        log("AE compensation range " + c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
                + ", step " + c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)
                + ", max AF/AE regions " + c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF)
                + "/" + c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE));
        double base = measure(0, c), dark = measure(-1.5f, c), light = measure(1.5f, c), reset = measure(0, c);
        check(base > 5 && base < 245, "Use a lit scene with midtones, baseline=" + base);
        check(dark < Math.min(base, reset) - 3 && light > Math.max(base, reset) + 3,
                "EV did not darken/brighten the preview");
        check(Math.abs(reset - base) <= Math.max(6, base * .12), "Reset did not restore baseline");
        tap(c);
    }

    @Override public void onStart() {
        int status = Activity.RESULT_CANCELED;
        try {
            app = startActivitySync(new Intent().setClassName("cam.dazz.rust", "cam.dazz.rust.DazzActivity")
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            camera = (Handler)field(app, "cameraHandler");
            lens = "back";
            awaitEngine(null);
            measureLens();
            CameraManager manager = (CameraManager)app.getSystemService(Context.CAMERA_SERVICE);
            boolean hasFront = false;
            for (String id : manager.getCameraIdList()) {
                hasFront |= Integer.valueOf(CameraCharacteristics.LENS_FACING_FRONT).equals(
                        manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING));
            }
            lens = "front";
            if (hasFront) {
                Object previous = engine;
                check((Boolean)app.getClass().getMethod("flipCamera").invoke(app), "Camera flip rejected");
                awaitEngine(previous);
                measureLens();
            } else log("not advertised by device");
            status = Activity.RESULT_OK;
            result.putString("result", "PASS");
        } catch (Throwable t) {
            result.putString("failure", Log.getStackTraceString(t));
        } finally {
            result.putString("measurements", report.toString());
            if (app != null) {
                File output = new File(app.getFilesDir(), "camera-controls-check.txt");
                try (FileWriter writer = new FileWriter(output)) {
                    writer.write(report.toString());
                    writer.write(result.getString("failure", "PASS"));
                    result.putString("file", output.getAbsolutePath());
                } catch (Exception ex) {
                    result.putString("writeError", ex.toString());
                }
            }
            finish(status, result);
        }
    }
}
