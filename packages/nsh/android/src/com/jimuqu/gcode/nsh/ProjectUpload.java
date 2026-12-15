package com.jimuqu.gcode.nsh;

final class ProjectUpload {
    private boolean cancelled;
    private boolean dispatched;
    private Runnable stop;

    synchronized boolean begin() {
        if (cancelled || dispatched) return false;
        dispatched = true;
        return true;
    }

    synchronized boolean dispatched() { return dispatched; }
    synchronized boolean cancelled() { return cancelled; }

    void register(Runnable action) {
        synchronized (this) {
            if (!cancelled) {
                stop = action;
                return;
            }
        }
        action.run();
    }

    void cancel() {
        Runnable action;
        synchronized (this) {
            cancelled = true;
            action = stop;
            stop = null;
        }
        if (action != null) action.run();
    }

    synchronized void release() { stop = null; }
}
