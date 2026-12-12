import { Buffer } from 'node:buffer';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { copyFile, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import process from 'node:process';

const platforms = {
  'darwin-aarch64': ['macos-arm64', 'aarch64-apple-darwin'],
  'darwin-x86_64': ['macos-x64', 'x86_64-apple-darwin'],
  'windows-x86_64': ['windows-x64', 'x86_64-pc-windows-msvc'],
  'windows-aarch64': ['windows-arm64', 'aarch64-pc-windows-msvc'],
};

function parseVersion(version) {
  const match =
    /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(alpha|beta|rc)(?:\.(0|[1-9]\d*))?)?$/.exec(
      version,
    );
  if (!match) throw new Error(`Invalid release version: ${version}`);
  const [, major, minor, patch, channel, sequence] = match;
  return {
    prerelease: Boolean(channel),
    precedence: [
      BigInt(major),
      BigInt(minor),
      BigInt(patch),
      BigInt(['alpha', 'beta', 'rc', undefined].indexOf(channel)),
      BigInt(sequence === undefined ? -1 : sequence),
    ],
  };
}

function artifactNames(version, platform) {
  const [suffix] = platforms[platform];
  const base = `Timelet-${version}-${suffix}`;
  return platform.startsWith('darwin')
    ? { archive: `${base}.app.tar.gz`, installer: `${base}.dmg` }
    : { archive: `${base}-setup.exe` };
}

async function onlyFile(dir, extension) {
  const matches = (await readdir(dir)).filter((name) => name.endsWith(extension));
  if (matches.length !== 1) throw new Error(`Expected one ${extension} in ${dir}`);
  return path.join(dir, matches[0]);
}

async function stage(version, platform, output) {
  const [, target] = platforms[platform];
  const bundle = path.join('src-tauri', 'target', target, 'release', 'bundle');
  const { archive, installer } = artifactNames(version, platform);
  await mkdir(output, { recursive: true });
  const source = installer
    ? await onlyFile(path.join(bundle, 'macos'), '.app.tar.gz')
    : await onlyFile(path.join(bundle, 'nsis'), '.exe');
  await copyFile(source, path.join(output, archive));
  await copyFile(`${source}.sig`, path.join(output, `${archive}.sig`));
  if (installer) {
    await copyFile(await onlyFile(path.join(bundle, 'dmg'), '.dmg'), path.join(output, installer));
  }
}

async function checksum(file) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

async function manifest(version, prerelease, directory, repository, releaseMetadata, verifierDir) {
  const { body, publishedAt } = JSON.parse(await readFile(releaseMetadata, 'utf8'));
  const config = JSON.parse(await readFile('src-tauri/tauri.conf.json', 'utf8'));
  const publicKey = path.join(verifierDir, 'updater.pub');
  const detachedSignature = path.join(verifierDir, 'updater.sig');
  await writeFile(publicKey, Buffer.from(config.plugins.updater.pubkey, 'base64'));

  const manifest = {
    version,
    notes: body ?? '',
    pub_date: publishedAt || new Date().toISOString(),
    platforms: {},
  };
  const files = [];
  for (const platform of Object.keys(platforms)) {
    const { archive, installer } = artifactNames(version, platform);
    const signatureFile = `${archive}.sig`;
    const signature = (await readFile(path.join(directory, signatureFile), 'utf8')).trim();
    const decodedSignature = Buffer.from(signature, 'base64');
    await writeFile(detachedSignature, decodedSignature);
    execFileSync(
      'minisign',
      ['-Vm', path.join(directory, archive), '-p', publicKey, '-x', detachedSignature],
      {
        stdio: 'inherit',
      },
    );
    const trustedComment = decodedSignature.toString('utf8').split('\n')[2] ?? '';
    if (!trustedComment.trimEnd().endsWith(`\tversion:${version}`)) {
      throw new Error(`Signature for ${archive} does not bind release version ${version}`);
    }
    manifest.platforms[platform] = {
      url: `https://github.com/${repository}/releases/download/v${version}/${archive}`,
      signature,
    };
    files.push(archive, signatureFile);
    if (installer) files.push(installer);
  }

  const channel = prerelease ? 'beta.json' : 'latest.json';
  await writeFile(path.join(directory, channel), `${JSON.stringify(manifest, null, 2)}\n`);
  files.push(channel);
  const checksums = await Promise.all(
    files.sort().map(async (file) => `${await checksum(path.join(directory, file))}  ${file}`),
  );
  await writeFile(path.join(directory, 'SHA256SUMS.txt'), `${checksums.join('\n')}\n`);
}

const [command, tag, ...args] = process.argv.slice(2);
if (!tag?.startsWith('v')) throw new Error('A v-prefixed release tag is required');
const version = tag.slice(1);
const { prerelease, precedence } = parseVersion(version);

switch (command) {
  case 'prepare':
    await writeFile(args[0], JSON.stringify({ version }));
    break;
  case 'channel':
    console.log(prerelease ? 'beta' : 'stable');
    break;
  case 'stage':
    await stage(version, ...args);
    break;
  case 'manifest':
    await manifest(version, prerelease, ...args);
    break;
  case 'newer': {
    const previous = parseVersion(args[0]).precedence;
    const difference = precedence.findIndex((part, index) => part !== previous[index]);
    console.log(difference >= 0 && precedence[difference] > previous[difference]);
    break;
  }
  default:
    throw new Error(`Unknown release command: ${command}`);
}
