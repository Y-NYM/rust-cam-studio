package cam.dazz.rust;

/** Sensor-space metering square for a tap in the top-left based viewfinder. */
final class FocusArea {
    final int left, top, size;

    private FocusArea(int left, int top, int size) {
        this.left = left;
        this.top = top;
        this.size = size;
    }

    static FocusArea fromTap(float u, float v, float aspect, float fisheye,
                             int streamWidth, int streamHeight, int rotation, boolean front,
                             int left, int top, int width, int height) {
        // Match film.glsl's distortion and center crop before undoing the display transform.
        if (fisheye > 0.001f) {
            float x = (2 * u - 1) * Math.max(1f, aspect);
            float y = (2 * v - 1) * Math.max(1f, 1f / aspect);
            float scale = 1 + fisheye * (x * x + y * y);
            u = 0.5f + (u - 0.5f) * scale;
            v = 0.5f + (v - 0.5f) * scale;
        }
        u = Math.max(0, Math.min(1, u));
        v = Math.max(0, Math.min(1, v));
        float streamAspect = (float) streamWidth / streamHeight;
        float sourceAspect = rotation % 180 == 0 ? streamAspect : 1f / streamAspect;
        if (aspect > sourceAspect) v = 0.5f + (v - 0.5f) * sourceAspect / aspect;
        else u = 0.5f + (u - 0.5f) * aspect / sourceAspect;
        if (front) u = 1 - u;
        float sx, sy;
        switch (rotation) {
            case 90: sx = v; sy = 1 - u; break;
            case 180: sx = 1 - u; sy = 1 - v; break;
            case 270: sx = 1 - v; sy = u; break;
            default: sx = u; sy = v;
        }

        // Camera2 additionally crops the zoom rectangle to the configured stream aspect.
        int visibleWidth = Math.max(1, Math.min(width, Math.round(height * streamAspect)));
        int visibleHeight = Math.max(1, Math.min(height, Math.round(width / streamAspect)));
        left += (width - visibleWidth) / 2;
        top += (height - visibleHeight) / 2;
        int size = Math.max(1, Math.min(visibleWidth, visibleHeight) / 8);
        int x = Math.round(sx * visibleWidth) - size / 2;
        int y = Math.round(sy * visibleHeight) - size / 2;
        return new FocusArea(left + Math.max(0, Math.min(visibleWidth - size, x)),
                top + Math.max(0, Math.min(visibleHeight - size, y)), size);
    }
}
