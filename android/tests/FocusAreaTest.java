package cam.dazz.rust;

/** Host-side tests, no Android framework or camera required. */
public final class FocusAreaTest {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static void center(FocusArea area, int x, int y) {
        check(Math.abs(area.left + area.size / 2 - x) <= 1, "Incorrect horizontal position");
        check(Math.abs(area.top + area.size / 2 - y) <= 1, "Incorrect vertical position");
    }

    public static void main(String[] args) {
        // Landscape sensor, portrait viewfinder, centered 2x zoom crop.
        center(FocusArea.fromTap(.25f, .4f, .75f, 0, 1280, 960, 90, false,
                1000, 750, 2000, 1500), 1800, 1875);
        center(FocusArea.fromTap(.25f, .4f, .75f, 0, 1280, 960, 90, true,
                1000, 750, 2000, 1500), 1800, 1125);
        center(FocusArea.fromTap(.25f, .4f, .75f, 0, 1280, 960, 270, true,
                1000, 750, 2000, 1500), 2200, 1875);
        // A square viewfinder adds a second crop on top of a 16:9 stream.
        center(FocusArea.fromTap(.25f, .25f, 1, 0, 1280, 720, 0, false,
                0, 0, 4000, 3000), 1438, 938);
        center(FocusArea.fromTap(.25f, .25f, 1, 0, 1280, 720, 180, false,
                0, 0, 4000, 3000), 2563, 2063);
        center(FocusArea.fromTap(.75f, .5f, 1, .4f, 1000, 1000, 0, false,
                0, 0, 1000, 1000), 775, 500);
        for (int rotation : new int[]{0, 90, 180, 270}) {
            for (boolean front : new boolean[]{false, true}) {
                for (float aspect : new float[]{.75f, .85f, 1, 16f / 9}) {
                    for (float u : new float[]{0, .5f, 1}) {
                        for (float v : new float[]{0, .5f, 1}) {
                            FocusArea a = FocusArea.fromTap(u, v, aspect, .4f, 1280, 720,
                                    rotation, front, 1000, 750, 2000, 1500);
                            check(a.size > 0 && a.left >= 1000 && a.left + a.size <= 3000,
                                    "Metering square outside zoom crop");
                            check(a.top >= 937 && a.top + a.size <= 2062,
                                    "Metering square outside visible 16:9 stream");
                        }
                    }
                }
            }
        }
        System.out.println("FocusAreaTest passed");
    }
}
