#import "../desktop/native/macos_remote_desktop.m"

int main(void) {
    @autoreleasepool {
        GCodeRemoteDesktopSession *session = [[GCodeRemoteDesktopSession alloc]
            initWithZoomed:NO readyCb:NULL frameCb:NULL endedCb:NULL userData:NULL];
        if (!session) return 1;
        __block int delivered = 0;
        [session enqueueInput:^{ delivered++; }];
        dispatch_sync(session->_inputQueue, ^{});
        if (delivered != 1) return 2;

        dispatch_suspend(session->_inputQueue);
        [session enqueueInput:^{ delivered++; }];
        void *handle = (__bridge_retained void *)session;
        gcode_rd_session_cancel_input(handle);
        dispatch_resume(session->_inputQueue);
        gcode_rd_session_stop(handle);
        if (delivered != 1 || session->_mouseHeld) return 3;
        return 0;
    }
}
