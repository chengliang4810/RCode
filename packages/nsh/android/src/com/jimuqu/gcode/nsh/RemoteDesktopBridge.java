package com.jimuqu.gcode.nsh;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.ConnectivityManager;
import android.net.Network;
import android.util.Base64;

import com.longbridge.nsh.NshHostReply;
import com.longbridge.nsh.NshView;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ThreadFactory;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import java.util.regex.Pattern;

/**
 * Ported from RemoteDesktopBridge in ios/RemoteDesktopBridge.swift. Native capture receiver only:
 * no permission prompts, Host settings writes, WebView, stored credential, frame persistence or
 * input replay. A frame is acknowledged only after {@link BitmapFactory} decoded it.
 *
 * <p>Reachability uses {@link ConnectivityManager} instead of NWPathMonitor and falls back to
 * "online" when the host app holds no ACCESS_NETWORK_STATE; the retry/backoff contract is unchanged.
 */
public final class RemoteDesktopBridge {
    private static final Pattern OWNER = Pattern.compile("^desktop-[0-9]{1,16}$");
    private static final Set<String> TERMINAL_CODES = Set.of(
            "disabled", "unsupported", "helper_unavailable", "authentication_required", "permission_denied", "runtime_changed");

    private final Activity activity;
    private final HostLeaseProvider leases;
    private final NshView view;
    private final Consumer<Map<String, Object>> events;
    private final Object lock = new Object();
    private final ExecutorService io;
    private final ExecutorService inputs = inputQueue();
    private final ScheduledExecutorService scheduler;
    private Session session;
    private boolean foreground = true;
    private volatile boolean online = true;
    private volatile boolean destroyed;
    private ConnectivityManager.NetworkCallback network;

    private static final class Session {
        final String owner;
        final RemoteDesktopTransport transport;
        final Object writeLock = new Object();
        Thread task;
        ScheduledFuture<?> heartbeat;
        ScheduledFuture<?> frameDeadline;
        int queued;
        RemoteDesktopTransport.Socket socket;
        long attempt;
        String attemptError;
        long frameSequence;
        Long pendingFrame;
        boolean live;
        int failures;
        boolean desiredZoom;
        boolean sentZoom;
        boolean zoomSupported;
        boolean syncingZoom;
        boolean fallback;
        boolean terminal;
        boolean retiring;
        int inputCount;
        long inputWindow;
        long startupDeadline;

        Session(String owner, RemoteDesktopTransport transport, boolean zoomed) {
            this.owner = owner;
            this.transport = transport;
            this.desiredZoom = zoomed;
        }
    }

    private static final class Decoded {
        final int width;
        final int height;
        final String source;

        Decoded(int width, int height, String source) {
            this.width = width;
            this.height = height;
            this.source = source;
        }
    }

    public RemoteDesktopBridge(Activity activity, HostLeaseProvider leases, NshView view) {
        this(activity, leases, view, event -> view.send("remoteDesktop.event", event));
    }

    RemoteDesktopBridge(Activity activity, HostLeaseProvider leases, NshView view, Consumer<Map<String, Object>> events) {
        this.activity = activity;
        this.leases = leases;
        this.view = view;
        this.events = events;
        this.io = Executors.newCachedThreadPool(daemon("gcode-desktop"));
        this.scheduler = Executors.newScheduledThreadPool(2, daemon("gcode-desktop-scheduler"));
        if (activity != null) observeReachability();
    }

    static ExecutorService inputQueue() {
        return new ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS,
                new ArrayBlockingQueue<>(31), daemon("gcode-desktop-input"));
    }

    private static ThreadFactory daemon(String name) {
        return runnable -> {
            Thread thread = new Thread(runnable, name);
            thread.setDaemon(true);
            return thread;
        };
    }

    public void install() {
        view.handle("remoteDesktop.open", (data, reply) -> {
            try { open(data); reply.resolve(true); }
            catch (RemoteDesktopFailure failure) { reply.reject(failure.code); }
            catch (RuntimeException failure) { reply.reject("connection_failed"); }
        });
        view.handle("remoteDesktop.close", (data, reply) -> {
            Object owner = data instanceof Map ? ((Map<?, ?>) data).get("owner") : null;
            Runnable close = detachSession(owner);
            dispatch(() -> {
                close.run();
                return true;
            }, reply);
        });
        view.handle("remoteDesktop.input", (data, reply) -> {
            Session value = liveOwner(data);
            if (value == null) { reply.resolve(false); return; }
            long attempt;
            synchronized (lock) {
                attempt = value.attempt;
                if (!current(value, attempt) || !value.live) { reply.resolve(false); return; }
            }
            try {
                Map<String, Object> message = projectInput(data);
                inputs.execute(() -> {
                    if (!current(value, attempt)) { reply.resolve(false); return; }
                    try {
                        synchronized (lock) {
                            if (!value.live) { reply.resolve(false); return; }
                            long now = System.nanoTime() / 1_000_000_000L;
                            if (now != value.inputWindow) {
                                value.inputWindow = now;
                                value.inputCount = 0;
                            }
                            if (++value.inputCount > 128) throw RemoteDesktopFailure.of("rate_limited");
                        }
                        send(message, value, attempt);
                        reply.resolve(true);
                    } catch (RemoteDesktopFailure failure) {
                        rejectInput(value, attempt, failure.code, reply);
                    }
                });
            } catch (java.util.concurrent.RejectedExecutionException full) {
                rejectInput(value, attempt, "rate_limited", reply);
            } catch (RemoteDesktopFailure failure) {
                rejectInput(value, attempt, failure.code, reply);
            }
        });
        view.handle("remoteDesktop.view", (data, reply) -> dispatchOwned(data, reply, (value, attempt) -> {
            Boolean zoomed = booleanValue(data instanceof Map ? ((Map<?, ?>) data).get("zoomed") : null);
            if (zoomed == null) throw RemoteDesktopFailure.of("invalid_message");
            synchronized (lock) {
                if (!current(value, attempt)) return false;
                value.desiredZoom = zoomed;
            }
            syncZoom(value, attempt);
            return true;
        }));
        view.handle("remoteDesktop.ack", (data, reply) -> dispatchOwned(data, reply, (value, attempt) -> {
            Object frameValue = data instanceof Map ? ((Map<?, ?>) data).get("frame") : null;
            synchronized (lock) {
                if (!current(value, attempt)) return false;
                Double frame = number(frameValue);
                if (frame == null || Math.rint(frame) != frame) throw RemoteDesktopFailure.of("invalid_message");
                if (value.pendingFrame == null || value.pendingFrame.doubleValue() != frame) return false;
                value.pendingFrame = null;
                if (value.frameDeadline != null) {
                    value.frameDeadline.cancel(false);
                    value.frameDeadline = null;
                }
            }
            send(Map.of("type", "ack"), value, attempt);
            synchronized (lock) {
                if (!current(value, attempt)) return false;
                value.failures = 0;
                if (!value.live) {
                    value.live = true;
                    state(value, "live", null);
                }
            }
            return true;
        }));
    }

    private void rejectInput(Session value, long attempt, String code, NshHostReply reply) {
        if (!current(value, attempt)) { reply.resolve(false); return; }
        failAttempt(value, attempt, code);
        reply.reject(code);
    }

    private interface OwnedCall {
        boolean run(Session value, long attempt) throws RemoteDesktopFailure;
    }

    private void dispatchOwned(Object data, NshHostReply reply, OwnedCall call) {
        Session value = liveOwner(data);
        if (value == null) { reply.resolve(false); return; }
        long attempt;
        synchronized (lock) { attempt = value.attempt; }
        dispatch(() -> {
            if (!current(value, attempt)) return false;
            try { return call.run(value, attempt); }
            catch (RemoteDesktopFailure failure) {
                if (!current(value, attempt)) return false;
                throw failure;
            }
        }, reply);
    }


    /** onResume/onPause. */
    public void setForeground(boolean active) {
        if (destroyed) return;
        boolean changed;
        synchronized (lock) {
            changed = foreground != active;
            foreground = active;
        }
        if (!changed) return;
        if (active) foreground();
        else background();
    }

    public void invalidate() {
        Session value;
        synchronized (lock) {
            value = session;
        }
        if (value == null) return;
        state(value, "closed", "runtime_changed");
        stopSession();
    }

    public void shutdown() {
        destroyed = true;
        ConnectivityManager manager = activity == null ? null
                : (ConnectivityManager) activity.getSystemService(Activity.CONNECTIVITY_SERVICE);
        ConnectivityManager.NetworkCallback registered = network;
        network = null;
        if (manager != null && registered != null) {
            try {
                manager.unregisterNetworkCallback(registered);
            } catch (RuntimeException ignored) {
                // The callback may already be gone with the process.
            }
        }
        invalidate();
        inputs.shutdown();
        io.shutdown();
        scheduler.shutdownNow();
    }

    void open(Object data) throws RemoteDesktopFailure {
        synchronized (lock) {
            if (destroyed || !foreground) throw RemoteDesktopFailure.of("invalid_message");
            if (session != null) throw RemoteDesktopFailure.of("occupied");
        }
        if (!(data instanceof Map)) throw RemoteDesktopFailure.of("invalid_message");
        Map<?, ?> args = (Map<?, ?>) data;
        Object owner = args.get("owner");
        if (!(owner instanceof String) || !OWNER.matcher((String) owner).matches()) {
            throw RemoteDesktopFailure.of("invalid_message");
        }
        Boolean zoomed = booleanValue(args.get("zoomed"));
        if (zoomed == null) throw RemoteDesktopFailure.of("invalid_message");
        RemoteDesktopTransport transport;
        try {
            HostLease lease = leases.capture(null);
            if (lease == null) throw RemoteDesktopFailure.of("authentication_required");
            transport = RemoteDesktopTransport.of(lease);
        } catch (RemoteDesktopFailure failure) {
            throw failure;
        } catch (Exception error) {
            throw RemoteDesktopFailure.of("authentication_required");
        }
        Session value = new Session((String) owner, transport, zoomed);
        synchronized (lock) {
            if (destroyed || !foreground || session != null || !transport.isCurrent()) {
                transport.release();
                throw RemoteDesktopFailure.of("connection_failed");
            }
            session = value;
        }
        watch(value);
    }

    private void start(Session value) {
        Thread thread = new Thread(() -> runLoop(value), "gcode-desktop-session-" + value.owner);
        thread.setDaemon(true);
        synchronized (lock) {
            if (session != value || !foreground || destroyed || value.task != null || value.terminal || value.retiring) return;
            value.task = thread;
        }
        thread.start();
    }

    private void watch(Session value) {
        value.transport.onRetire(() -> retireRoute(value));
        start(value);
    }

    private void retireRoute(Session value) {
        synchronized (lock) {
            if (session != value || value.retiring) return;
            value.retiring = true;
            value.live = false;
            state(value, "connecting", null);
        }
        stopDetachedSession(value);
        Session next;
        synchronized (lock) {
            if (session != value) return;
            RemoteDesktopTransport replacement = foreground && !destroyed && !value.terminal
                    ? value.transport.followVerifiedRelay() : null;
            if (replacement == null) {
                state(value, "closed", "runtime_changed");
                session = null;
                return;
            }
            next = new Session(value.owner, replacement, value.desiredZoom);
            next.frameSequence = value.frameSequence;
            session = next;
        }
        watch(next);
    }

    private Session liveOwner(Object data) {
        Object owner = data instanceof Map ? ((Map<?, ?>) data).get("owner") : null;
        synchronized (lock) {
            return session != null && session.owner.equals(owner) && current(session, session.attempt) ? session : null;
        }
    }


    private boolean current(Session value, long attempt) {
        synchronized (lock) {
            return session == value && !value.retiring && value.attempt == attempt && value.transport.isCurrent()
                    && foreground && !Thread.currentThread().isInterrupted();
        }
    }

    private void state(Session value, String phase, String code) {
        Map<String, Object> payload = new LinkedHashMap<>();
        payload.put("owner", value.owner);
        payload.put("type", "state");
        payload.put("phase", phase);
        if (code != null) payload.put("code", code);
        synchronized (lock) {
            if (session == value && (!value.retiring || !"live".equals(phase))) {
                events.accept(payload);
            }
        }
    }

    private void stopAttempt(Session value) {
        RemoteDesktopTransport.Socket socket;
        synchronized (lock) {
            value.attempt++;
            value.live = false;
            value.pendingFrame = null;
            value.syncingZoom = false;
            if (value.heartbeat != null) {
                value.heartbeat.cancel(false);
                value.heartbeat = null;
            }
            if (value.frameDeadline != null) {
                value.frameDeadline.cancel(false);
                value.frameDeadline = null;
            }
            value.queued = 0;
            socket = value.socket;
            value.socket = null;
        }
        if (socket != null) socket.close();
    }

    private void failAttempt(Session value, long attempt, String code) {
        RemoteDesktopTransport.Socket socket;
        synchronized (lock) {
            if (!current(value, attempt)) return;
            value.attemptError = code;
            value.live = false;
            socket = value.socket;
        }
        if (socket != null) socket.close();
    }

    Runnable detachSession(Object owner) {
        synchronized (lock) {
            if (session == null || !session.owner.equals(owner)) return () -> {};
            Session value = session;
            session = null;
            return () -> stopDetachedSession(value);
        }
    }

    private void stopDetachedSession(Session value) {
        Thread task;
        synchronized (lock) {
            task = value.task;
            value.task = null;
        }
        if (task != null && task != Thread.currentThread()) task.interrupt();
        stopAttempt(value);
        value.transport.release();
    }

    private void stopSession() {
        Session value;
        synchronized (lock) {
            value = session;
            session = null;
        }
        if (value == null) return;
        stopDetachedSession(value);
    }

    private void background() {
        Session value;
        synchronized (lock) {
            value = session;
        }
        if (value == null) return;
        if (!value.terminal) state(value, "paused", null);
        Thread task;
        synchronized (lock) {
            task = value.task;
            value.task = null;
        }
        if (task != null) task.interrupt();
        stopAttempt(value);
    }

    private void foreground() {
        Session value;
        synchronized (lock) {
            value = session;
        }
        // The native boundary also recovers if the app was suspended before handling its
        // background effect. It never revives an explicitly denied session.
        if (value == null || value.task != null || value.terminal) return;
        if (!value.transport.isCurrent()) {
            invalidate();
            return;
        }
        start(value);
    }

    private void runLoop(Session value) {
        String lastError = null;
        try {
            while (!Thread.currentThread().isInterrupted()) {
                synchronized (lock) {
                    if (session != value) break;
                }
                if (!value.transport.isCurrent()) {
                    retireRoute(value);
                    break;
                }
                if (!online) {
                    state(value, "closed", lastError == null ? "connection_failed" : lastError);
                    if (!retryWait(value, 0)) break;
                    continue;
                }
                long attempt;
                synchronized (lock) {
                    attempt = value.attempt;
                    value.attemptError = null;
                    value.fallback = false;
                    value.zoomSupported = false;
                    value.sentZoom = false;
                }
                state(value, "connecting", lastError);
                try {
                    RemoteDesktopTransport.Response capability = value.transport.capability();
                    if (!current(value, attempt)) break;
                    if (capability.status == 401 || capability.status == 403) {
                        throw RemoteDesktopFailure.of("authentication_required");
                    }
                    if (capability.status == 501) throw RemoteDesktopFailure.of("unsupported");
                    Boolean supported = booleanValue(capability.body.get("supported"));
                    Boolean enabled = booleanValue(capability.body.get("enabled"));
                    if (capability.status != 200 || supported == null || enabled == null) {
                        throw RemoteDesktopFailure.of("connection_failed");
                    }
                    if (!supported) throw RemoteDesktopFailure.of("unsupported");
                    if (!enabled) throw RemoteDesktopFailure.of("disabled");
                    long deadline;
                    synchronized (lock) {
                        value.startupDeadline = activityUptime() + 60_000;
                        deadline = value.startupDeadline;
                    }
                    RemoteDesktopTransport.Socket socket = value.transport.open();
                    if (!current(value, attempt)) {
                        socket.close();
                        break;
                    }
                    if (activityUptime() >= deadline) {
                        socket.close();
                        throw RemoteDesktopFailure.of("connection_failed");
                    }
                    synchronized (lock) {
                        if (!current(value, attempt)) {
                            socket.close();
                            break;
                        }
                        value.socket = socket;
                    }
                    heartbeat(value, attempt);
                    // No native WebRTC stack: request the Host's existing compatibility stream
                    // instead of embedding a browser peer.
                    long remaining = Math.max(1, (deadline - activityUptime()) / 1000);
                    frameDeadline(value, attempt, remaining * 1000);
                    while (current(value, attempt)) {
                        Object message = socket.receive(30_000);
                        if (!current(value, attempt)) break;
                        receive(message, value, attempt);
                    }
                    String errorCode;
                    synchronized (lock) {
                        errorCode = value.attemptError;
                    }
                    throw RemoteDesktopFailure.of(errorCode == null ? "connection_failed" : errorCode);
                } catch (RemoteDesktopFailure failure) {
                    synchronized (lock) {
                        if (session != value || value.retiring || value.task != Thread.currentThread()) return;
                        if (TERMINAL_CODES.contains(failure.code)) value.terminal = true;
                    }
                    if (Thread.currentThread().isInterrupted()) return;
                    if (!value.transport.isCurrent()) {
                        retireRoute(value);
                        break;
                    }
                    String code = failure.code;
                    stopAttempt(value);
                    lastError = code;
                    state(value, "closed", code);
                    if (TERMINAL_CODES.contains(code)) break;
                    int failures;
                    synchronized (lock) {
                        failures = value.failures;
                    }
                    long delay = !online ? 0 : code.equals("permission_required") ? 60 : Math.min(1L << Math.min(failures, 5), 30);
                    synchronized (lock) {
                        value.failures = Math.min(failures + 1, 6);
                    }
                    if (!retryWait(value, delay)) break;
                }
            }
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        } finally {
            synchronized (lock) {
                if (value.task == Thread.currentThread()) {
                    value.task = null;
                    if (session == value) stopAttempt(value);
                }
            }
        }
    }

    private boolean retryWait(Session value, long seconds) throws InterruptedException {
        synchronized (lock) {
            if (session != value || value.retiring || !foreground) return false;
            if (seconds > 0) lock.wait(seconds * 1000);
            else while (!online && session == value && foreground && !value.retiring) lock.wait();
            return session == value && !value.retiring && foreground;
        }
    }


    private void heartbeat(Session value, long attempt) {
        synchronized (lock) {
            if (!current(value, attempt)) return;
            if (value.heartbeat != null) value.heartbeat.cancel(false);
            value.heartbeat = scheduler.scheduleAtFixedRate(() -> {
                if (!current(value, attempt)) return;
                try {
                    send(Map.of("type", "ping"), value, attempt);
                } catch (RemoteDesktopFailure failure) {
                    failAttempt(value, attempt, "connection_failed");
                }
            }, 5, 5, TimeUnit.SECONDS);
        }
    }

    private void frameDeadline(Session value, long attempt, long millis) {
        synchronized (lock) {
            if (!current(value, attempt)) return;
            if (value.frameDeadline != null) value.frameDeadline.cancel(false);
            value.frameDeadline = scheduler.schedule(() -> failAttempt(value, attempt, "connection_failed"),
                    Math.max(1, millis), TimeUnit.MILLISECONDS);
        }
    }

    private void rearmFrameDeadline(Session value, long attempt) {
        long delay;
        synchronized (lock) {
            delay = value.live ? 15_000 : Math.min(15_000, Math.max(1, value.startupDeadline - activityUptime()));
        }
        frameDeadline(value, attempt, delay);
    }

    private void requestFallback(Session value, long attempt) throws RemoteDesktopFailure {
        synchronized (lock) {
            if (value.fallback) return;
            value.fallback = true;
        }
        send(Map.of("type", "fallback"), value, attempt);
        rearmFrameDeadline(value, attempt);
    }

    private void receive(Object message, Session value, long attempt) throws RemoteDesktopFailure, InterruptedException {
        if (message instanceof byte[]) {
            byte[] data = (byte[]) message;
            boolean fallback;
            synchronized (lock) {
                fallback = value.fallback;
            }
            synchronized (lock) {
                if (!fallback || value.pendingFrame != null) throw RemoteDesktopFailure.of("invalid_message");
            }

            if (data.length == 0 || data.length > RemoteDesktopTransport.INCOMING_LIMIT) {
                throw RemoteDesktopFailure.of("invalid_message");
            }
            Decoded decoded = decode(data);
            if (!current(value, attempt)) throw RemoteDesktopFailure.of("connection_failed");
            long sequence;
            synchronized (lock) {
                value.frameSequence++;
                value.pendingFrame = value.frameSequence;
                sequence = value.frameSequence;
            }
            rearmFrameDeadline(value, attempt);
            Map<String, Object> event = new LinkedHashMap<>();
            event.put("owner", value.owner);
            event.put("type", "frame");
            event.put("frame", sequence);
            event.put("width", (long) decoded.width);
            event.put("height", (long) decoded.height);
            event.put("source", decoded.source);
            synchronized (lock) {
                if (current(value, attempt)) events.accept(event);
            }
            return;
        }
        if (!(message instanceof String)) throw RemoteDesktopFailure.of("invalid_message");
        String text = (String) message;
        if (text.getBytes(java.nio.charset.StandardCharsets.UTF_8).length > 96 * 1024) {
            throw RemoteDesktopFailure.of("invalid_message");
        }
        Object parsed;
        try { parsed = RuntimeBridgeJson.parse(text, 16); }
        catch (RuntimeBridgeFailure invalid) { throw RemoteDesktopFailure.of("invalid_message"); }
        if (!(parsed instanceof Map)) throw RemoteDesktopFailure.of("invalid_message");
        Map<?, ?> signal = (Map<?, ?>) parsed;
        Object type = signal.get("type");
        if (!(type instanceof String)) throw RemoteDesktopFailure.of("invalid_message");
        if (type.equals("error")) {
            Object code = signal.get("code");
            throw RemoteDesktopFailure.of(code instanceof String ? (String) code : "connection_failed");
        }
        if (type.equals("ready")) {
            synchronized (lock) {
                value.zoomSupported = Boolean.TRUE.equals(booleanValue(signal.get("zoomQuality")));
            }
            syncZoom(value, attempt);
            requestFallback(value, attempt);
        } else if (type.equals("offer") || type.equals("rtc-failed")) {
            requestFallback(value, attempt);
        } else if (type.equals("transport") && "tunnel".equals(signal.get("transport"))) {
            return;
        } else if (!type.equals("ice") && !type.equals("pong")) {
            throw RemoteDesktopFailure.of("invalid_message");
        }
    }

    private void syncZoom(Session value, long attempt) throws RemoteDesktopFailure {
        synchronized (lock) {
            if (!value.zoomSupported || value.socket == null || value.syncingZoom) return;
            value.syncingZoom = true;
        }
        try {
            while (current(value, attempt)) {
                boolean desired;
                boolean sent;
                synchronized (lock) {
                    desired = value.desiredZoom;
                    sent = value.sentZoom;
                }
                if (desired == sent) return;
                send(Map.of("type", "view", "zoomed", desired), value, attempt);
                synchronized (lock) {
                    if (value.attempt == attempt) value.sentZoom = desired;
                }
            }
        } finally {
            synchronized (lock) {
                if (value.attempt == attempt) value.syncingZoom = false;
            }
        }
    }

    private void send(Map<String, Object> message, Session value, long attempt) throws RemoteDesktopFailure {
        synchronized (value.writeLock) {
            RemoteDesktopTransport.Socket socket;
            synchronized (lock) {
                if (!current(value, attempt) || value.socket == null || value.attemptError != null || value.queued >= 32) {
                    throw RemoteDesktopFailure.of("connection_failed");
                }
                socket = value.socket;
                value.queued++;
            }
            try {
                String text;
                try { text = RuntimeBridgeJson.stringify(message); }
                catch (RuntimeBridgeFailure invalid) { throw RemoteDesktopFailure.of("invalid_message"); }
                if (text.getBytes(java.nio.charset.StandardCharsets.UTF_8).length > 96 * 1024) {
                    throw RemoteDesktopFailure.of("invalid_message");
                }
                socket.send(text);
                if (!current(value, attempt)) throw RemoteDesktopFailure.of("connection_failed");
            } catch (RemoteDesktopFailure failure) {
                failAttempt(value, attempt, "connection_failed");
                throw failure;
            } finally {
                synchronized (lock) {
                    if (value.attempt == attempt) value.queued--;
                }
            }
        }
    }

    private static Decoded decode(byte[] data) throws RemoteDesktopFailure {
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(data, 0, data.length, bounds);
        if (!"image/jpeg".equals(bounds.outMimeType)) throw RemoteDesktopFailure.of("decode_failed");
        int width = bounds.outWidth;
        int height = bounds.outHeight;
        if (width <= 0 || height <= 0 || width > 2560 || height > 2560 || (long) width * height > 2560L * 1440) {
            throw RemoteDesktopFailure.of("decode_failed");
        }
        BitmapFactory.Options full = new BitmapFactory.Options();
        full.inPreferredConfig = Bitmap.Config.ARGB_8888;
        Bitmap bitmap = BitmapFactory.decodeByteArray(data, 0, data.length, full);
        if (bitmap == null) throw RemoteDesktopFailure.of("decode_failed");
        try {
            if (bitmap.getWidth() != width || bitmap.getHeight() != height) throw RemoteDesktopFailure.of("decode_failed");
        } finally {
            bitmap.recycle();
        }
        return new Decoded(width, height, "data:image/jpeg;base64," + Base64.encodeToString(data, Base64.NO_WRAP));
    }

    static Map<String, Object> projectInput(Object data) throws RemoteDesktopFailure {
        if (!(data instanceof Map)) throw RemoteDesktopFailure.of("invalid_message");
        Object inputValue = ((Map<?, ?>) data).get("input");
        if (!(inputValue instanceof Map)) throw RemoteDesktopFailure.of("invalid_message");
        Map<?, ?> input = (Map<?, ?>) inputValue;
        Object type = input.get("type");
        if (!(type instanceof String)) throw RemoteDesktopFailure.of("invalid_message");
        Map<String, Object> projected = new LinkedHashMap<>();
        projected.put("type", type);
        if (type.equals("release")) return projected;
        if (type.equals("pointer")) {
            Object action = input.get("action");
            Double x = number(input.get("x"));
            Double y = number(input.get("y"));
            if (!(action instanceof String) || !Set.of("move", "down", "up", "click", "right").contains(action)) {
                throw RemoteDesktopFailure.of("invalid_message");
            }
            if (x == null || y == null || x < 0 || x > 1 || y < 0 || y > 1) throw RemoteDesktopFailure.of("invalid_message");
            projected.put("action", action);
            projected.put("x", x);
            projected.put("y", y);
            return projected;
        }
        if (type.equals("scroll")) {
            Double dx = number(input.get("dx"));
            Double dy = number(input.get("dy"));
            if (dx == null || dy == null) throw RemoteDesktopFailure.of("invalid_message");
            projected.put("dx", Math.max(-1000d, Math.min(1000d, dx)));
            projected.put("dy", Math.max(-1000d, Math.min(1000d, dy)));
            return projected;
        }
        if (type.equals("text")) {
            Object text = input.get("text");
            if (!(text instanceof String) || ((String) text).isEmpty() || ((String) text).length() > 1024) {
                throw RemoteDesktopFailure.of("invalid_message");
            }
            projected.put("text", text);
            return projected;
        }
        if (type.equals("key")) {
            Object key = input.get("key");
            if (!(key instanceof String) || !Set.of("Enter", "Backspace", "Tab", "Escape", "ArrowUp", "ArrowDown",
                    "ArrowLeft", "ArrowRight", "Delete", "Home", "End", "PageUp", "PageDown").contains(key)) {
                throw RemoteDesktopFailure.of("invalid_message");
            }
            projected.put("key", key);
            return projected;
        }
        throw RemoteDesktopFailure.of("invalid_message");
    }

    private static Boolean booleanValue(Object value) {
        return value instanceof Boolean ? (Boolean) value : null;
    }

    private static Double number(Object value) {
        if (!(value instanceof Number) || value instanceof Boolean) return null;
        double result = ((Number) value).doubleValue();
        if (Double.isNaN(result) || Double.isInfinite(result)) return null;
        return result;
    }

    private static long activityUptime() {
        return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
    }

    private void observeReachability() {
        try {
            ConnectivityManager manager = (ConnectivityManager) activity.getSystemService(Activity.CONNECTIVITY_SERVICE);
            if (manager == null) return;
            ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
                @Override public void onAvailable(Network network) {
                    synchronized (lock) {
                        online = true;
                        lock.notifyAll();
                    }
                }


                @Override public void onLost(Network network) {
                    online = false;
                }
            };
            manager.registerDefaultNetworkCallback(callback);
            network = callback;
            online = manager.getActiveNetwork() != null;
        } catch (RuntimeException error) {
            // Without ACCESS_NETWORK_STATE the bridge stays optimistic; retries still back off.
            online = true;
        }
    }

    private void dispatch(Call call, NshHostReply reply) {
        try {
            io.execute(() -> {
                try {
                    reply.resolve(call.run());
                } catch (RemoteDesktopFailure failure) {
                    reply.reject(failure.code);
                } catch (RuntimeException error) {
                    reply.reject("connection_failed");
                }
            });
        } catch (java.util.concurrent.RejectedExecutionException error) {
            reply.reject("connection_failed");
        }
    }

    private interface Call {
        Object run() throws RemoteDesktopFailure;
    }
}
