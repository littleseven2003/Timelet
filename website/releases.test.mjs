import test from 'node:test';
import assert from 'node:assert/strict';
import { available, device, download, fallback, newest, platforms, routes } from './releases.ts';

test('only accept newer versions in the requested channel', () => {
  assert.equal(
    newest('stable', ['0.0.9', '0.2.0-beta.3', '../', 'v1.2.3', '01.1.0', null]),
    fallback.stable,
  );
  assert.equal(newest('stable', ['1.2.3', '1.12.0', '1.3.4']), '1.12.0');
  assert.equal(newest('beta', ['2.0.0', '1.0.0-rc.4', '0.2.0-beta.2']), fallback.beta);
  assert.equal(newest('beta', ['0.2.0-beta.10', '0.2.0-beta.9']), '0.2.0-beta.10');
});

test('v0.1.0 only shipped the Apple Silicon installer', () => {
  assert.deepEqual(
    platforms.map((_, i) => available('0.1.0', i)),
    [true, false, false, false],
  );
  assert.equal(
    download('0.1.0', 0, platforms[0].file),
    'https://github.com/littleseven2003/Timelet/releases/download/v0.1.0/Timelet-0.1.0-macos-arm64.dmg',
  );
});

test('stable fallback covers all four installers', () => {
  assert.equal(fallback.stable, '0.2.0');
  platforms.forEach((_, i) => assert.ok(available(fallback.stable, i)));
});

test('each route keeps the release path for all installers and checksums', () => {
  routes.forEach((host, i) => {
    const prefix =
      (i ? 'https://' + host + '/' : '') +
      'https://github.com/littleseven2003/Timelet/releases/download/v0.2.0-beta.3/';
    for (const { file } of platforms)
      assert.equal(download(fallback.beta, i, file), prefix + 'Timelet-0.2.0-beta.3-' + file);
    assert.equal(download(fallback.beta, i), prefix + 'SHA256SUMS.txt');
  });
});

test('prefer architecture hints over compatibility user agents and skip mobile', () => {
  assert.equal(device('Macintosh Intel', 'arm', 0), 0);
  assert.equal(device('Macintosh', 'x86', 0), 1);
  assert.equal(device('Windows NT', 'x86', 0), 2);
  assert.equal(device('Windows NT', 'arm', 0), 3);
  assert.equal(device('Macintosh', '', 5), -1);
  assert.equal(device('iPhone Mobile', 'arm', 5), -1);
});
