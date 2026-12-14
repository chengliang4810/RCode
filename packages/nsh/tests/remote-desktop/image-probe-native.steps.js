// Real renderer probe only. Main must opt into a native --target; never use this
// script to inject a successful Image event or ACK into the headless fixture.
await app.waitFor('id:remote-desktop-image-probe');
await app.waitUntil(() => app.texts().some(text => text.startsWith('png:detail=decoded:')));
await app.waitUntil(() => app.texts().some(text => text.startsWith('jpeg:detail=decoded:')));
await app.waitUntil(() => app.texts().some(text => text.startsWith('broken:detail=error:')));
await app.press('id:probe-get-size');
await app.waitUntil(() => app.texts().some(text => text.startsWith('getSize:success:')));
console.log('[remote-image-native-probe] ' + JSON.stringify(app.texts()));
const png = app.texts().find(text => text.startsWith('png:detail=decoded:'));
const jpeg = app.texts().find(text => text.startsWith('jpeg:detail=decoded:'));
const size = app.texts().find(text => text.startsWith('getSize:success:'));
expect(JSON.parse(size.slice('getSize:success:'.length))).toEqual({ width: 1, height: 1 });
expect(JSON.parse(png.slice('png:detail=decoded:'.length))).toEqual({ width: 1, height: 1 });
expect(JSON.parse(jpeg.slice('jpeg:detail=decoded:'.length))).toEqual({ width: 16, height: 9 });
expect(app.texts().join('\n')).toMatch(/png:start=\d+;load=[1-9]\d*;error=0;/);
expect(app.texts().join('\n')).toMatch(/jpeg:start=\d+;load=[1-9]\d*;error=0;/);
expect(app.texts().join('\n')).toMatch(/broken:start=\d+;load=0;error=[1-9]\d*;/);
