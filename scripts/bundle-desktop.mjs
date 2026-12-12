import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const tauriDir = path.join(rootDir, 'src-tauri');
const tauriConfig = JSON.parse(readFileSync(path.join(tauriDir, 'tauri.conf.json'), 'utf8'));

const productName = tauriConfig.productName || 'Timelet';
const version = tauriConfig.version;

const hostMacArch = process.arch === 'arm64' ? 'arm64' : 'x64';
const rawTarget =
  process.argv[2] ?? (process.platform === 'win32' ? 'windows-x64' : `macos-${hostMacArch}`);
const normalizedTarget =
  rawTarget === 'macos'
    ? `macos-${hostMacArch}`
    : rawTarget === 'windows'
      ? 'windows-x64'
      : rawTarget;

const profiles = {
  'macos-arm64': {
    os: 'macos',
    arch: 'arm64',
    rustTarget: process.arch === 'arm64' ? null : 'aarch64-apple-darwin',
    bundles: 'app,dmg',
    bundleDir: 'dmg',
    ext: '.dmg',
    outputName: `${productName}-${version}-macos-arm64.dmg`,
  },
  'macos-x64': {
    os: 'macos',
    arch: 'x64',
    rustTarget: process.arch === 'x64' ? null : 'x86_64-apple-darwin',
    bundles: 'app,dmg',
    bundleDir: 'dmg',
    ext: '.dmg',
    outputName: `${productName}-${version}-macos-x64.dmg`,
  },
  'windows-x64': {
    os: 'windows',
    arch: 'x64',
    rustTarget: 'x86_64-pc-windows-msvc',
    bundles: 'nsis',
    bundleDir: 'nsis',
    ext: '.exe',
    outputName: `${productName}-${version}-windows-x64-setup.exe`,
  },
  'windows-arm64': {
    os: 'windows',
    arch: 'arm64',
    rustTarget: 'aarch64-pc-windows-msvc',
    bundles: 'nsis',
    bundleDir: 'nsis',
    ext: '.exe',
    outputName: `${productName}-${version}-windows-arm64-setup.exe`,
  },
};

const profile = profiles[normalizedTarget];
if (!profile) {
  console.error(`不支持的打包目标: ${rawTarget}（可选: ${Object.keys(profiles).join(', ')}）`);
  process.exit(1);
}

const targetBase = profile.rustTarget
  ? path.join(tauriDir, 'target', profile.rustTarget, 'release', 'bundle')
  : path.join(tauriDir, 'target', 'release', 'bundle');
const bundleOutputDir = path.join(targetBase, profile.bundleDir);

// 清理同一产物目录下历史安装包，确保本次构建后只保留唯一的新产物。
if (existsSync(bundleOutputDir)) {
  for (const name of readdirSync(bundleOutputDir)) {
    if (name.endsWith(profile.ext)) {
      rmSync(path.join(bundleOutputDir, name), { force: true });
    }
  }
}

// Local installers are built without release credentials.
const tauriArgs = [
  'exec',
  'tauri',
  'build',
  '--bundles',
  profile.bundles,
  '--config',
  JSON.stringify({ bundle: { createUpdaterArtifacts: false } }),
];
if (profile.rustTarget) {
  tauriArgs.push('--target', profile.rustTarget);
}
tauriArgs.push('--no-sign', '--', '--locked');

execFileSync('pnpm', tauriArgs, {
  cwd: rootDir,
  stdio: 'inherit',
  shell: process.platform === 'win32',
});

const builtFiles = existsSync(bundleOutputDir)
  ? readdirSync(bundleOutputDir).filter((name) => name.endsWith(profile.ext))
  : [];

if (builtFiles.length !== 1) {
  console.error(
    `预期生成 1 个 ${profile.ext} 产物，实际找到 ${builtFiles.length} 个（目录: ${bundleOutputDir}）`,
  );
  process.exit(1);
}

const sourcePath = path.join(bundleOutputDir, builtFiles[0]);
const destPath = path.join(bundleOutputDir, profile.outputName);
if (sourcePath !== destPath) {
  renameSync(sourcePath, destPath);
}

console.log(`已输出标准化安装包: ${path.relative(rootDir, destPath)}`);
