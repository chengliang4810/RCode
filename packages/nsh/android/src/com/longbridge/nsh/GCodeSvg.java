package com.longbridge.nsh;

import android.graphics.Bitmap;
import java.nio.ByteBuffer;

public final class GCodeSvg {
    private GCodeSvg() {}

    public static Bitmap decode(byte[] svg, int width, int height) {
        int[] size = new int[4];
        float[] points = new float[2];
        if (Native.svg(svg, -1, 1f, size, points) == null) return null;
        float scale = fit(points[0], points[1], width, height);
        if (scale == 0) return null;
        byte[] rgba = Native.svg(svg, 0, scale, size, points);
        if (rgba == null || size[0] <= 0 || size[1] <= 0 || rgba.length != 4L * size[0] * size[1]) return null;
        Bitmap image = Bitmap.createBitmap(size[0], size[1], Bitmap.Config.ARGB_8888);
        image.copyPixelsFromBuffer(ByteBuffer.wrap(rgba));
        return image;
    }

    static float fit(float w, float h, int width, int height) {
        if (!(w > 0 && h > 0) || width <= 0 || height <= 0) return 0;
        float scale = Math.min(Math.min(width, 2048) / w, Math.min(height, 2048) / h);
        return Float.isFinite(scale) ? scale : 0;
    }
}
