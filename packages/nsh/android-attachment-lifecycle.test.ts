import { existsSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { expect, test } from 'vitest';

const directory = path.dirname(fileURLToPath(import.meta.url));

test('Android cancels a waiting picker, queued selection and in-flight project upload by request and lease', () => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'nsh-attachment-lifecycle-'));
  const stubs: Record<string, string> = {
    'android/app/Activity.java': `package android.app;
      public class Activity {
        public static final int RESULT_OK = -1;
        public final java.io.File folder; public Runnable onPick; public int launches, requestCode;
        public Activity(java.io.File folder) { this.folder = folder; }
        public java.io.File getFilesDir() { return folder; }
        public String getPackageName() { return "fixture"; }
        public android.content.ContentResolver getContentResolver() { return new android.content.ContentResolver(); }
        public void startActivityForResult(android.content.Intent intent, int request) { launches++; requestCode = request; onPick.run(); }
      }`,
    'android/content/Intent.java': `package android.content;
      public class Intent {
        public static final String ACTION_OPEN_DOCUMENT="open", CATEGORY_OPENABLE="openable";
        public static final String EXTRA_ALLOW_MULTIPLE="multiple", EXTRA_MIME_TYPES="mimeTypes";
        public static final int FLAG_GRANT_READ_URI_PERMISSION=1;
        public android.net.Uri data;
        public ClipData clip;
        public Intent(String action) {} public Intent addCategory(String value) { return this; }
        public Intent setType(String value) { return this; } public Intent addFlags(int value) { return this; }
        public android.net.Uri getData() { return data; }
        public ClipData getClipData() { return clip; }
        public Intent putExtra(String key, boolean value) { return this; }
        public Intent putExtra(String key, String[] value) { return this; }
      }`,
    'android/content/ClipData.java': `package android.content;
      public class ClipData {
        public int getItemCount() { return 2; }
        public Item getItemAt(int index) { return new Item(); }
        public static class Item { public android.net.Uri getUri() { return new android.net.Uri(); } }
      }`,
    'android/net/Uri.java': 'package android.net; public class Uri {}',
    'android/content/ContentResolver.java': `package android.content;
      public class ContentResolver {
        public String getType(android.net.Uri uri) { return "text/plain"; }
        public android.database.Cursor query(android.net.Uri uri, String[] projection, String selection, String[] args, String sort) { return null; }
        public java.io.InputStream openInputStream(android.net.Uri uri) { return new java.io.ByteArrayInputStream("fixture".getBytes(java.nio.charset.StandardCharsets.UTF_8)); }
      }`,
    'android/util/Log.java': 'package android.util; public class Log { public static int w(String tag, String message, Throwable error) { return 0; } }',
    'android/util/Base64.java': 'package android.util; public class Base64 { public static final int NO_WRAP=2; public static String encodeToString(byte[] data, int flags) { return java.util.Base64.getEncoder().encodeToString(data); } }',
    'com/longbridge/nsh/NshHostReply.java': `package com.longbridge.nsh;
      public interface NshHostReply { void resolve(Object value); void reject(String error); }`,
    'com/longbridge/nsh/NshView.java': `package com.longbridge.nsh;
      public class NshView {
        public interface Handler { void call(Object data, NshHostReply reply); }
        public final java.util.Map<String,Handler> handlers = new java.util.HashMap<>();
        public void handle(String name, Handler handler) { handlers.put(name, handler); }
      }`,
    'com/example/gcode/nsh/NativeHandlers.java': `package com.jimuqu.gcode.nsh;
      public class NativeHandlers {
        public interface Bridge { void install(); void invalidate(); }
        public interface Foreground { void setForeground(boolean value); }
        public interface ActivityResultSink { boolean onActivityResult(int request, int result, android.content.Intent intent); }
        public static void post(Runnable work) { work.run(); }
      }`,
    'com/example/gcode/nsh/HostLease.java': `package com.jimuqu.gcode.nsh;
      public class HostLease {
        public static class Scope {
          public final String hostID, lease;
          public Scope(String host, String lease) { this.hostID=host; this.lease=lease; }
          public boolean equals(Object value) { return value instanceof Scope && hostID.equals(((Scope)value).hostID) && lease.equals(((Scope)value).lease); }
          public int hashCode() { return hostID.hashCode() ^ lease.hashCode(); }
        }
      }`,
    'com/example/gcode/nsh/HostLeaseProvider.java': 'package com.jimuqu.gcode.nsh; public interface HostLeaseProvider {}',
    'com/example/gcode/nsh/Check.java': `package com.jimuqu.gcode.nsh;
      import java.util.*; import java.util.concurrent.*;
      public class Check {
        static class Runtime implements HostLeaseProvider, AttachmentRuntime {
          public int uploads;
          int port;
          public Map<String,Object> uploadProjectFile(HostLease.Scope scope, String directory, byte[] data, String name, String mime, ProjectUpload upload) throws Exception {
            var response = RuntimeBridgeHttp.read("http://127.0.0.1:" + port + "/upload", "PUT", Map.of(), data,
                1024, 1000, 4000, socket -> upload.register(() -> {
                  try { socket.close(); } catch (java.io.IOException ignored) {}
                }), upload::begin);
            if (response.status!=200) throw new AssertionError("upload failed");
            return Map.of("name",name);
          }
          public void validateAttachmentHost(HostLease.Scope scope) {}
          public Map<String,Object> uploadPlain(HostLease.Scope scope, byte[] data, String name, String mime) {
            uploads++;
            if (!scope.hostID.equals("fixture") || !new String(data,java.nio.charset.StandardCharsets.UTF_8).equals("fixture") || !mime.equals("text/plain")) throw new AssertionError("picker descriptor mismatch");
            return Map.of("uri","file:///fixture.txt","name",name,"mime",mime);
          }
          public AttachmentRuntime.Operation contactOperation(HostLease.Scope s,String id,Integer g,String r,AttachmentReceiptJournal.DraftContext c,AttachmentReceiptJournal j) { throw new AssertionError(); }
          public AttachmentRuntime.Operation restoreOperation(AttachmentReceiptJournal.Record r,HostLease.Scope s,AttachmentReceiptJournal j) { throw new AssertionError(); }
        }
        static Object pick(com.longbridge.nsh.NshView view) throws Exception { return pick(view, "files"); }
        static Object pick(com.longbridge.nsh.NshView view, String kind) throws Exception {
          return call(view,"runtime.pickAttachment",Map.of("kind",kind,"requestId",UUID.randomUUID().toString(),"expectedHost",Map.of("hostID","fixture","lease","lease")));
        }
        static Object call(com.longbridge.nsh.NshView view, String handler, Map<String,Object> input) throws Exception {
          return start(view,handler,input).get(2,TimeUnit.SECONDS);
        }
        static CompletableFuture<Object> start(com.longbridge.nsh.NshView view, String handler, Map<String,Object> input) {
          CompletableFuture<Object> done = new CompletableFuture<>();
          view.handlers.get(handler).call(input,new com.longbridge.nsh.NshHostReply() {
            public void resolve(Object value) { done.complete(value); }
            public void reject(String error) { done.completeExceptionally(new AssertionError(error)); }
          });
          return done;
        }
        public static void main(String[] args) throws Exception {
          String projectRoute = AttachmentUploadPolicy.projectRoute("D:\\\\work +#&", "\\u4e2d+%.txt");
          if (!projectRoute.equals("/api/fs/upload?directory=D%3A%2Fwork%20%2B%23%26&path=%E4%B8%AD%2B%25.txt")) throw new AssertionError(projectRoute);
          for (String name : List.of("../out", "a/b", "a\\\\b", ".", "x:stream")) {
            try { AttachmentUploadPolicy.projectRoute("/work", name); throw new AssertionError(name); }
            catch (AttachmentUploadPolicy.Failure invalid) {}
          }
          for (String root : List.of("relative", "/a/../b", "//network")) {
            try { AttachmentUploadPolicy.projectRoute(root, "a.txt"); throw new AssertionError(root); }
            catch (AttachmentUploadPolicy.Failure invalid) {}
          }
          android.app.Activity activity = new android.app.Activity(new java.io.File(args[0]));
          com.longbridge.nsh.NshView view = new com.longbridge.nsh.NshView();
          Runtime runtime = new Runtime();
          AttachmentBridge bridge = new AttachmentBridge(activity,runtime,view);
          activity.onPick = () -> bridge.onActivityResult(activity.requestCode,0,null);
          bridge.install(); if (pick(view) != null) throw new AssertionError("cancel must resolve null");
          bridge.invalidate(); bridge.setForeground(true); if (pick(view) != null) throw new AssertionError("cancel must resolve null");
          bridge.invalidate(); bridge.setForeground(true); if (pick(view) != null) throw new AssertionError("cancel must resolve null");
          if (activity.launches != 3) throw new AssertionError("picker did not reopen: " + activity.launches);
          if (runtime.uploads != 0) throw new AssertionError("cancelled picker uploaded");
          activity.onPick = () -> {
            android.content.Intent result = new android.content.Intent("result"); result.data = new android.net.Uri();
            bridge.onActivityResult(activity.requestCode,android.app.Activity.RESULT_OK,result);
          };
          if (!(pick(view) instanceof Map<?,?> file) || runtime.uploads != 0 || !file.get("uri").toString().startsWith("local-attachment:")) throw new AssertionError("select must stage on device");
          call(view,"runtime.uploadStagedAttachment",Map.of("uri",file.get("uri"),"name",file.get("name"),"mime",file.get("mime"),"expectedHost",Map.of("hostID","fixture","lease","lease")));
          if (runtime.uploads != 1) throw new AssertionError("send must upload once");
          activity.onPick = () -> { bridge.invalidate(); bridge.onActivityResult(activity.requestCode,android.app.Activity.RESULT_OK,new android.content.Intent("stale")); };
          if (pick(view) != null || runtime.uploads != 1) throw new AssertionError("retired selection uploaded");
          bridge.setForeground(true);
          activity.onPick = () -> {
            android.content.Intent result = new android.content.Intent("result"); result.clip = new android.content.ClipData();
            bridge.onActivityResult(activity.requestCode,android.app.Activity.RESULT_OK,result);
          };
          if (!((pick(view, "images")) instanceof List<?> batch) || batch.size() != 2 || runtime.uploads != 1) throw new AssertionError("photo batch must stage without uploading");
          activity.onPick = () -> {
            if (!ForegroundHold.held()) throw new AssertionError("icon picker must preserve the foreground lease");
            bridge.onActivityResult(activity.requestCode,0,null);
          };
          if (pick(view, "project-icon") != null || ForegroundHold.held()) throw new AssertionError("icon cancellation must release the hold");
          activity.onPick = () -> {
            if (!ForegroundHold.held()) throw new AssertionError("icon picker must preserve the foreground lease");
            android.content.Intent result = new android.content.Intent("result"); result.data = new android.net.Uri();
            bridge.onActivityResult(activity.requestCode,android.app.Activity.RESULT_OK,result);
          };
          if (!(pick(view, "project-icon") instanceof Map<?,?> icon) || !"Zml4dHVyZQ==".equals(icon.get("base64")) || icon.get("uri") != null || runtime.uploads != 1) throw new AssertionError("icon must return only selected bytes and metadata");
          if (ForegroundHold.held()) throw new AssertionError("picker hold leaked");
          var host=Map.of("hostID","fixture","lease","lease");
          var waiting=Map.<String,Object>of("requestId","waiting","expectedHost",host,"kind","files");
          CountDownLatch launched=new CountDownLatch(1);
          activity.onPick=launched::countDown;
          var pending=start(view,"runtime.pickAttachment",waiting);
          if (!launched.await(2,TimeUnit.SECONDS)) throw new AssertionError("picker did not start");
          int previous=activity.requestCode;
          var wrong=Map.<String,Object>of("requestId","waiting","expectedHost",Map.of("hostID","fixture","lease","other"));
          try {
            call(view,"runtime.cancelAttachment",wrong);
            throw new AssertionError("different lease accepted");
          } catch (ExecutionException rejected) {
            if (pending.isDone()) throw new AssertionError("different lease cancelled picker");
          }
          if (call(view,"runtime.cancelAttachment",waiting)!=null || pending.get(2,TimeUnit.SECONDS)!=null || ForegroundHold.held())
            throw new AssertionError("cancel must unblock selection without activity result");
          activity.onPick=()->{
            android.content.Intent result=new android.content.Intent("late");
            result.data=new android.net.Uri();
            bridge.onActivityResult(previous,android.app.Activity.RESULT_OK,result);
            if (!ForegroundHold.held()) throw new AssertionError("late result released new picker");
            bridge.onActivityResult(activity.requestCode,0,null);
          };
          if (pick(view)!=null) throw new AssertionError("stale picker result adopted");
          var upload=Map.<String,Object>of("requestId","upload","expectedHost",host,"directory","/fixture");
          int beforeInvalid=activity.launches;
          for (String key : List.of("overwrite","assistantID","path")) {
            var invalid=new HashMap<>(upload);
            invalid.put(key, key.equals("overwrite") ? Boolean.TRUE : null);
            try {
              call(view,"runtime.uploadProjectFile",invalid);
              throw new AssertionError("accepted unexpected project upload field: " + key);
            } catch (ExecutionException rejected) {
              if (!"attachment_upload_invalid".equals(rejected.getCause().getMessage())) throw rejected;
            }
          }
          if (activity.launches!=beforeInvalid || ForegroundHold.held()) throw new AssertionError("invalid upload opened picker");
          var explicitKind=new HashMap<>(upload);
          explicitKind.put("kind","files");
          activity.onPick=()->bridge.onActivityResult(activity.requestCode,0,null);
          if (call(view,"runtime.uploadProjectFile",explicitKind)!=null || activity.launches!=beforeInvalid+1 || ForegroundHold.held())
            throw new AssertionError("valid project picker did not cancel cleanly");
          try(var server=new java.net.ServerSocket(0,1,java.net.InetAddress.getByName("127.0.0.1"))) {
            runtime.port=server.getLocalPort();
            server.setSoTimeout(3000);
            activity.onPick=()->{
              var result=new android.content.Intent("result");
              result.data=new android.net.Uri();
              bridge.onActivityResult(activity.requestCode,android.app.Activity.RESULT_OK,result);
            };
            var blocked=start(view,"runtime.uploadProjectFile",upload);
            try(var socket=server.accept()) {
              socket.setSoTimeout(3000);
              var reader=new java.io.BufferedReader(new java.io.InputStreamReader(socket.getInputStream()));
              if (!reader.readLine().startsWith("PUT ")) throw new AssertionError("upload not dispatched");
              while (!reader.readLine().isEmpty()) {}
              char[] received=new char[7];
              for (int offset=0;offset<received.length;) {
                int read=reader.read(received,offset,received.length-offset);
                if (read<0) throw new AssertionError("incomplete upload");
                offset+=read;
              }
              if (!new String(received).equals("fixture")) throw new AssertionError("unexpected upload");
              int launches=activity.launches;
              var queued=start(view,"runtime.pickAttachment",waiting);
              call(view,"runtime.cancelAttachment",waiting);
              call(view,"runtime.cancelAttachment",upload);
              try {
                blocked.get(2,TimeUnit.SECONDS);
                throw new AssertionError("dispatched upload silently cancelled");
              } catch (ExecutionException unknown) {
                if (!"attachment_upload_unknown".equals(unknown.getCause().getMessage())) throw unknown;
              }
              if (reader.read()!=-1) throw new AssertionError("cancel did not close transport");
              if (queued.get(2,TimeUnit.SECONDS)!=null || activity.launches!=launches)
                throw new AssertionError("cancelled upload or queued picker adopted");
            }
          }
          bridge.shutdown();
          System.out.println("picker reopening, cancelled/stale selections, exact file upload and hold cleanup passed");
        }
      }`,
  };
  try {
    const sources = Object.entries(stubs).map(([file, source]) => {
      const filename = path.join(root, file); mkdirSync(path.dirname(filename), { recursive: true }); writeFileSync(filename, source); return filename;
    });
    const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT ?? (process.platform === 'win32' ? path.join(os.homedir(),'AppData/Local/Android/Sdk') : '/opt/homebrew/share/android-commandlinetools');
    const jar = ['android-35','android-36'].map(api => path.join(sdk,'platforms',api,'android.jar')).find(existsSync);
    if (!jar) throw new Error('Android SDK platform 35 or 36 required');
    const production = ['AttachmentBridge', 'AttachmentRuntime', 'AttachmentReceiptJournal', 'AttachmentUploadPolicy', 'NativeHandlersJson', 'ForegroundHold', 'ProjectUpload', 'RuntimeBridgeHttp', 'RuntimeHostUri', 'PairedHostProbe', 'RuntimeBridgeJson', 'RuntimeBridgeFailure'];
    sources.push(...production.map(name => path.join(directory, 'android/src/com/jimuqu/gcode/nsh', name + '.java')));
    const compiled = path.join(root, 'classes');
    const build = spawnSync('javac', ['--release', '17', '-cp', jar, '-d', compiled, ...sources], { encoding: 'utf8', timeout: 20000 });
    expect(build.status, build.stdout + build.stderr).toBe(0);
    const result = spawnSync('java', ['-cp', [compiled, jar].join(path.delimiter), 'com.jimuqu.gcode.nsh.Check', root], { encoding: 'utf8', timeout: 10000 });
    expect(result.status, result.stdout + result.stderr).toBe(0);
  } finally { rmSync(root, { recursive: true, force: true }); }
}, 40000);
