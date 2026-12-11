package cam.dazz.rust;

/** Split a requested linear-light gain between Camera2 and the film renderer. */
final class Exposure {
    static final int GAIN_INDEX = 43; // uG[10].w in film.glsl
    final int steps;
    final float hardwareEv, residualGain;

    Exposure(float gain, float step, int min, int max) {
        if (!Float.isFinite(gain) || gain <= 0) gain = 1;
        if (!Float.isFinite(step) || step <= 0 || min > 0 || max < 0) {
            step = 0;
        }
        double ev = Math.log(gain) / Math.log(2);
        steps = step == 0 ? 0 : Math.max(min, Math.min(max, Math.round((float)(ev / step))));
        hardwareEv = steps * step;
        // Keep a neutral 1.0 exact so the shader can bypass its transfer functions.
        residualGain = Math.abs(ev - hardwareEv) < 0.00001 ? 1f
                : (float)(gain / Math.pow(2, hardwareEv));
    }
}
