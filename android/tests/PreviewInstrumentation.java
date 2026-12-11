package cam.dazz.rust.tests;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.SystemClock;
import android.util.Log;
import java.lang.reflect.Field;
import java.util.Locale;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Sample preview readbacks on the EGL thread of an unmodified release APK. */
public final class PreviewInstrumentation extends Instrumentation {
    private static final float ASPECT = 16f / 9f;
    private static final long WINDOW_MS = 5000;

    @Override public void onCreate(Bundle args) { super.onCreate(args); start(); }

    private static Field field(Object object, String name) throws ReflectiveOperationException {
        Field f = object.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            Activity activity = startActivitySync(new Intent().setClassName(
                    "cam.dazz.rust", "cam.dazz.rust.DazzActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            Field engineField = field(activity, "engine");
            Object engine;
            Handler handler;
            long deadline = SystemClock.uptimeMillis() + 30000;
            while (true) {
                engine = engineField.get(activity);
                if (engine != null && (handler = (Handler)field(engine, "handler").get(engine)) != null) break;
                if (SystemClock.uptimeMillis() >= deadline) throw new AssertionError("Camera engine timeout");
                SystemClock.sleep(50);
            }

            // Neutral exposure, contrast, saturation, gamma, gain and zero effects.
            // Keep the installed APK's uniform array length for compatibility.
            float[] film = new float[((float[])field(activity, "film").get(activity)).length];
            for (int i : new int[]{0, 1, 2, 12, 13, 14, 16, 17, 18}) film[i] = 1;
            film[15] = 0.72f;
            film[29] = 0.55f;
            if (film.length >= 44) film[43] = 1;
            activity.getClass().getMethod("setFilm", float[].class, byte[][].class, float.class)
                    .invoke(activity, film, new byte[5][], ASPECT);

            final Object target = engine;
            final Handler gpu = handler;
            final Field stamp = field(engine, "lastPreview"), aspect = field(engine, "aspect");
            CountDownLatch finished = new CountDownLatch(1);
            Throwable[] failure = {null};
            Runnable probe = new Runnable() {
                long warmup, start, previous;
                int frames;

                @Override public void run() {
                    try {
                        long now = SystemClock.uptimeMillis();
                        long current = stamp.getLong(target);
                        if (engineField.get(activity) != target) throw new AssertionError("Camera engine changed");
                        if (aspect.getFloat(target) != ASPECT || current == 0) {
                            if (start != 0 || now >= deadline) throw new AssertionError("16:9 preview unavailable");
                            warmup = 0;
                        } else if (warmup == 0) {
                            warmup = now;
                        } else if (start == 0 && now - warmup >= 1500) {
                            start = now;
                            previous = current;
                        } else if (start != 0) {
                            // Only compare for equality: these releases use different timestamp units.
                            if (current != previous) frames++;
                            previous = current;
                            long elapsed = now - start;
                            if (elapsed >= WINDOW_MS) {
                                result.putInt("preview_frames", frames);
                                result.putLong("elapsed_ms", elapsed);
                                result.putString("observed_fps", String.format(Locale.US, "%.2f", frames * 1000.0 / elapsed));
                                finished.countDown();
                                return;
                            }
                        }
                        if (!gpu.postDelayed(this, 8)) throw new AssertionError("EGL handler stopped");
                    } catch (Throwable ex) {
                        failure[0] = ex;
                        finished.countDown();
                    }
                }
            };
            if (!gpu.post(probe) || !finished.await(40, TimeUnit.SECONDS)) {
                gpu.removeCallbacks(probe);
                throw new AssertionError("Preview sample timeout");
            }
            if (failure[0] != null) throw failure[0];
            finish(Activity.RESULT_OK, result);
        } catch (Throwable ex) {
            result.putString("failure", Log.getStackTraceString(ex));
            finish(Activity.RESULT_CANCELED, result);
        }
    }
}
