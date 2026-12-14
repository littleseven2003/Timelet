export const repo = 'https://github.com/littleseven2003/Timelet';
export const routes = [
  'GitHub 直连',
  'ghfast.top',
  'gh-proxy.com',
  'gh-proxy.org',
  'hk.gh-proxy.org',
];
export const platforms = [
  { name: 'Mac · Apple 芯片', file: 'macos-arm64.dmg' },
  { name: 'Mac · Intel', file: 'macos-x64.dmg' },
  { name: 'Windows · x64', file: 'windows-x64-setup.exe' },
  { name: 'Windows · ARM64', file: 'windows-arm64-setup.exe' },
];
export const fallback = { stable: '0.1.0', beta: '0.2.0-beta.3' };
export type Channel = keyof typeof fallback;
export function available(version: string, index: number) {
  return index === 0 || version !== fallback.stable;
}
function via(index: number, url: string) {
  return index === 0 ? url : 'https://' + routes[index] + '/' + url;
}
export function download(version: string, line: number, file?: string) {
  const name = file ? 'Timelet-' + version + '-' + file : 'SHA256SUMS.txt';
  return via(line, repo + '/releases/download/v' + version + '/' + name);
}

export function newest(channel: Channel, versions: unknown[]) {
  let best = fallback[channel];
  const pattern = channel === 'stable' ? /^\d+\.\d+\.\d+$/ : /^\d+\.\d+\.\d+-beta\.\d+$/;
  const parts = (v: string) => v.split(/\.|-beta\./).map(Number);
  for (const v of versions) {
    if (typeof v !== 'string' || !pattern.test(v) || /(^|\.)0\d/.test(v)) continue;
    const old = parts(best);
    const next = parts(v);
    if (!next.every(Number.isSafeInteger)) continue;
    const i = next.findIndex((n, i) => n !== old[i]);
    if (i >= 0 && next[i] > old[i]) best = v;
  }
  return best;
}

async function json(url: string) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 3500);
  try {
    const response = await fetch(url, { signal: controller.signal, referrerPolicy: 'no-referrer' });
    if (response.ok) return await response.json();
  } catch {
    // Offline, timeout and CORS failures leave the bundled links usable.
  } finally {
    clearTimeout(timer);
  }
}

export async function refresh(update: (channel: Channel, version: string) => void) {
  const api = json('https://api.github.com/repos/littleseven2003/Timelet/releases?per_page=30');
  await Promise.all(
    (['stable', 'beta'] as const).map(async (channel) => {
      const path =
        channel === 'stable' ? 'latest/download/latest.json' : 'download/updater-beta/beta.json';
      const manifest = repo + '/releases/' + path;
      const [list, direct] = await Promise.all([api, json(manifest)]);
      const tags = Array.isArray(list)
        ? list
            .filter(
              (r) =>
                !r?.draft &&
                r?.prerelease === (channel === 'beta') &&
                typeof r.tag_name === 'string' &&
                r.tag_name.startsWith('v'),
            )
            .map((r) => r.tag_name.slice(1))
        : [];
      const current = newest(channel, [...tags, direct?.version]);
      if (tags.includes(current) || direct?.version === current) {
        update(channel, current);
        return;
      }
      const mirrors = await Promise.all(routes.slice(1).map((_, i) => json(via(i + 1, manifest))));
      update(
        channel,
        newest(
          channel,
          mirrors.map((m) => m?.version),
        ),
      );
    }),
  );
}

export function device(agent: string, arch: string, touch: number) {
  if (/Android|iPhone|iPad|Mobile/.test(agent)) return -1;
  const arm = /arm|aarch64/i.test(arch || agent);
  if (/Windows/.test(agent)) return arm ? 3 : 2;
  if (/Macintosh/.test(agent) && touch < 2) return !arm && /x86|x64/i.test(arch) ? 1 : 0;
  return -1;
}
