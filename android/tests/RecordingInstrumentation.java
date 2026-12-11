package cam.dazz.rust.tests;

import android.Manifest;
import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.MediaExtractor;
import android.media.MediaFormat;
import android.media.MediaMetadataRetriever;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import java.io.File;
import java.lang.reflect.Field;

/**
 * Run on a disposable emulator with CAMERA already granted. Pass -e audio true
 * with RECORD_AUDIO granted, then -e audio false after revoking it. The second
 * clip exercises onPause unless -e background false is supplied.
 */
public final class RecordingInstrumentation extends Instrumentation {
    private Bundle args;
    private final Bundle result = new Bundle();

    @Override public void onCreate(Bundle args) {
        this.args = args == null ? new Bundle() : args;
        start();
    }

    private static Object field(Object instance, String name) throws Exception {
        Field f = instance.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(instance);
    }

    private static void check(boolean condition, String detail) {
        if (!condition) throw new AssertionError(detail);
    }

    private static void await(Activity a, String name, boolean value) throws Exception {
        long deadline = SystemClock.elapsedRealtime() + 15000;
        while ((Boolean) field(a, name) != value) {
            check(SystemClock.elapsedRealtime() < deadline,
                    "Timeout waiting for " + name + "=" + value + ": " + field(a, "state"));
            SystemClock.sleep(20);
        }
    }

    private static Object awaitPreview(Activity a) throws Exception {
        long deadline = SystemClock.elapsedRealtime() + 30000;
        while (SystemClock.elapsedRealtime() < deadline) {
            Object engine = field(a, "engine");
            if (engine != null && field(engine, "readback") != null) return engine;
            SystemClock.sleep(100);
        }
        throw new AssertionError("No preview: " + field(a, "state"));
    }

    private static void toggle(Activity a) throws Exception {
        check((Boolean) a.getClass().getMethod("toggleVideo").invoke(a),
                "Recording toggle rejected: " + field(a, "state"));
    }

    private static final class Track {
        long first = -1, last = -1;
        int samples;
        void sample(long ptsUs) {
            check(ptsUs >= 0 && ptsUs > last, "Non-increasing PTS (us): " + last + " -> " + ptsUs);
            if (samples++ == 0) first = ptsUs;
            last = ptsUs;
        }
        @Override public String toString() {
            return samples + " samples [" + first / 1000 + ", " + last / 1000 + "] ms";
        }
    }

    private void inspect(File file, long wallMs, boolean audio, String label) throws Exception {
        check(file.length() > 0, "Missing or empty file: " + file);
        MediaMetadataRetriever retriever = new MediaMetadataRetriever();
        long durationMs;
        try {
            retriever.setDataSource(file.getAbsolutePath());
            durationMs = Long.parseLong(retriever.extractMetadata(
                    MediaMetadataRetriever.METADATA_KEY_DURATION));
        } finally {
            retriever.release();
        }
        Track video = new Track(), sound = new Track();
        MediaExtractor extractor = new MediaExtractor();
        try {
            extractor.setDataSource(file.getAbsolutePath());
            int videoIndex = -1, audioIndex = -1;
            for (int i = 0; i < extractor.getTrackCount(); i++) {
                MediaFormat format = extractor.getTrackFormat(i);
                String mime = format.getString(MediaFormat.KEY_MIME);
                if ("video/avc".equals(mime)) videoIndex = i;
                else if ("audio/mp4a-latm".equals(mime)) audioIndex = i;
                else throw new AssertionError("Unexpected track: " + mime);
                extractor.selectTrack(i);
            }
            check(videoIndex >= 0 && (audioIndex >= 0) == audio
                    && extractor.getTrackCount() == (audio ? 2 : 1), "Wrong video/audio tracks");
            while (extractor.getSampleTrackIndex() >= 0) {
                Track track = extractor.getSampleTrackIndex() == videoIndex ? video : sound;
                track.sample(extractor.getSampleTime());
                if (!extractor.advance()) break;
            }
        } finally {
            extractor.release();
        }
        String report = file + " wall=" + wallMs + " ms, MP4=" + durationMs
                + " ms, video=" + video + (audio ? ", audio=" + sound : "");
        result.putString(label, report);
        check(Math.abs(durationMs - wallMs) < 850, "Wrong container duration: " + report);
        check(video.samples >= 3 && video.first < 750000
                && Math.abs(video.last / 1000 - wallMs) < 850, "Wrong video timeline: " + report);
        if (audio) {
            check(sound.samples >= 3 && Math.abs(sound.first - video.first) < 750000
                    && Math.abs(sound.last - video.last) < 750000, "A/V skew: " + report);
        }
    }

    private File record(Activity a, Object engine, String label, long lengthMs,
                        boolean audio, boolean background) throws Exception {
        toggle(a);
        await(a, "recording", true);
        long start = SystemClock.elapsedRealtime();
        File file = (File) field(engine, "videoFile");
        result.putString(label, file.getAbsolutePath());
        SystemClock.sleep(lengthMs);
        check((Boolean) field(a, "recording"), "Recording stopped early: " + field(a, "state"));
        if (background) {
            runOnMainSync(() -> a.moveTaskToBack(true));
            await(a, "resumed", false);
        } else {
            toggle(a);
        }
        long elapsed = SystemClock.elapsedRealtime() - start;
        await(a, "recording", false);
        inspect(file, elapsed, audio, label);
        return file;
    }

    @Override public void onStart() {
        try {
            Activity a = startActivitySync(new Intent().setClassName("cam.dazz.rust",
                    "cam.dazz.rust.DazzActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            boolean audio = a.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                    == PackageManager.PERMISSION_GRANTED;
            if (args.containsKey("audio")) {
                check(audio == Boolean.parseBoolean(args.getString("audio")),
                        "Grant or revoke RECORD_AUDIO before running this test");
            }
            Object engine = awaitPreview(a);
            float[] film = ((float[]) field(a, "film")).clone();
            a.getClass().getMethod("setFilm", float[].class, byte[][].class, float.class)
                    .invoke(a, film, new byte[5][], 16f / 9f);
            SystemClock.sleep(500);
            File first = record(a, engine, "first", 4000, audio, false);
            File second = record(a, engine, "second", 2600, audio,
                    Boolean.parseBoolean(args.getString("background", "true")));
            check(!first.equals(second) && first.length() > 0, "Second clip replaced the first");
            result.putString("result", "PASS: two MP4 timelines, audio=" + audio);
            finish(Activity.RESULT_OK, result);
        } catch (Throwable ex) {
            result.putString("failure", Log.getStackTraceString(ex));
            finish(Activity.RESULT_CANCELED, result);
        }
    }
}
