package cam.dazz.rust;

/**
 * EGL's MediaRecorder surface and audio use the monotonic clock, whereas the
 * camera may include deep sleep or use an arbitrary epoch. Keep sensor cadence,
 * never its absolute time. A new instance is used for every recording.
 */
final class RecordingClock {
    private static final long MAX_SKEW_NS = 100_000_000L;
    private long anchorSensor, anchorMono, last;

    long presentationTime(long sensorNs, long nowNs) {
        long pts = nowNs;
        if (anchorSensor > 0 && sensorNs > anchorSensor) {
            long candidate = anchorMono + (sensorNs - anchorSensor);
            if (candidate > last && candidate >= nowNs - MAX_SKEW_NS
                    && candidate <= nowNs + MAX_SKEW_NS) {
                pts = candidate;
            } else {
                anchorSensor = 0; // sensor restarted, stalled, or jumped
            }
        } else {
            anchorSensor = 0;
        }
        if (anchorSensor == 0 && sensorNs > 0) {
            anchorSensor = sensorNs;
            anchorMono = nowNs;
        }
        // Encoders quantize ns to us. Do not submit equal PTS after rounding.
        last = Math.max(pts, last + 1_000L);
        return last;
    }
}
