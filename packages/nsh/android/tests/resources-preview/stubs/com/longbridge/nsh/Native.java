package com.longbridge.nsh;

final class Native {
    static native byte[] svg(byte[] bytes, int maxPx, float density, int[] size, float[] intrinsic);
}
