package cam.dazz.rust;

public final class RecordingClockTest {
    private static final long MS = 1_000_000L, HOUR = 3_600_000L * MS;
    private static void check(boolean ok) {
        if (!ok) throw new AssertionError("invalid recording time");
    }
    public static void main(String[] args) {
        for (long offset : new long[]{-6 * HOUR, 0, HOUR, 36 * HOUR}) {
            RecordingClock clock = new RecordingClock();
            long mono = 7 * HOUR, sensor = mono + offset;
            long first = clock.presentationTime(sensor, mono);
            check(first == mono);
            // Delivery jitter must not change camera cadence.
            check(clock.presentationTime(sensor + 33 * MS, mono + 45 * MS) == first + 33 * MS);
            long last = first + 33 * MS;
            for (long sample : new long[]{0, 123, 123, 100, 72 * HOUR, 27, Long.MAX_VALUE, 0}) {
                mono += 70 * MS;
                long pts = clock.presentationTime(sample, mono);
                check(pts / 1000 > last / 1000 && Math.abs(pts - mono) <= 100 * MS);
                last = pts;
            }
            check(clock.presentationTime(sensor + 4 * HOUR, mono + 4 * HOUR) == mono + 4 * HOUR);
        }
        System.out.println("RecordingClock OK");
    }
}
