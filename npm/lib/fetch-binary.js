// Mengunduh biner `zvx` dari GitHub Release, memverifikasi SHA-256, dan menyimpannya.
// Dipakai oleh peluncur (saat pertama dijalankan) dan oleh postinstall (opsional).
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const http = require('http');
const https = require('https');
const crypto = require('crypto');
const pkg = require('../package.json');

const REPO = process.env.ZVX_REPO || 'zyvex-star/zvx-cli';
// Versi biner di Release (bisa berbeda dari versi paket npm bila hanya pembungkusnya yang berubah)
const BIN_VERSION = pkg.binaryVersion || pkg.version;
const BASE = (process.env.ZVX_DOWNLOAD_BASE || `https://github.com/${REPO}/releases/download/v${BIN_VERSION}`).replace(/\/$/, '');
// Termux melaporkan process.platform = "android"
const ASSETS = {
  'linux-x64': 'zvx-linux-x86_64',
  'linux-arm64': 'zvx-linux-arm64',
  'android-arm64': 'zvx-android-arm64',
};

class InstallError extends Error {}

function platformKey() {
  return process.env.ZVX_PLATFORM || `${process.platform}-${process.arch}`;
}

function assetName() {
  const key = platformKey();
  const asset = ASSETS[key];
  if (!asset) {
    throw new InstallError(
      `platform "${key}" belum didukung (macOS dan Windows: coming soon).\n` +
        `Alternatif: pasang dari sumber dengan Rust:  cargo install --git https://github.com/${REPO}`
    );
  }
  return asset;
}

function cacheDir() {
  const base = process.env.ZVX_CACHE_DIR || path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache'), 'zvx');
  return path.join(base, BIN_VERSION);
}

/** Lokasi penyimpanan, berurutan: folder paket (dibersihkan saat uninstall), lalu cache pengguna. */
function locations(asset) {
  const list = [];
  if (process.env.ZVX_FORCE_CACHE !== '1') list.push(path.join(__dirname, '..', 'bin', 'zvx-bin'));
  list.push(path.join(cacheDir(), asset));
  return list;
}

function get(url, redirects = 5) {
  return new Promise((resolve, reject) => {
    const client = url.startsWith('https:') ? https : http;
    const req = client.get(url, { headers: { 'User-Agent': `zvx-cli/${pkg.version}` } }, (res) => {
      if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
        res.resume();
        if (redirects <= 0) return reject(new Error('terlalu banyak pengalihan'));
        return resolve(get(new URL(res.headers.location, url).toString(), redirects - 1));
      }
      if (res.statusCode !== 200) {
        res.resume();
        return reject(new Error(`HTTP ${res.statusCode} untuk ${url}`));
      }
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => resolve(Buffer.concat(chunks)));
      res.on('error', reject);
    });
    req.setTimeout(60000, () => req.destroy(new Error('waktu habis')));
    req.on('error', reject);
  });
}

function writeAtomic(dest, data) {
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  const tmp = `${dest}.${process.pid}.tmp`;
  try {
    fs.writeFileSync(tmp, data, { mode: 0o755 });
    fs.chmodSync(tmp, 0o755);
    fs.renameSync(tmp, dest);
  } catch (e) {
    try { fs.unlinkSync(tmp); } catch (_) { /* abaikan */ }
    throw e;
  }
}

/** Mengembalikan path biner; mengunduhnya dulu bila belum ada. */
async function ensureBinary({ quiet = false } = {}) {
  const asset = assetName();
  const spots = locations(asset);
  for (const p of spots) if (fs.existsSync(p)) return p;

  if (!quiet) console.error(`zvx: mengunduh biner ${asset} v${BIN_VERSION} (sekali saja)…`);
  let bin, sumText;
  try {
    [bin, sumText] = await Promise.all([get(`${BASE}/${asset}`), get(`${BASE}/${asset}.sha256`)]);
  } catch (e) {
    throw new InstallError(
      `gagal mengunduh ${asset}: ${e.message}\n` +
        `Periksa koneksi internet, dan pastikan Release v${BIN_VERSION} berisi ${asset} dan ${asset}.sha256 (${BASE}).`
    );
  }
  const expected = sumText.toString().trim().split(/\s+/)[0].toLowerCase();
  const actual = crypto.createHash('sha256').update(bin).digest('hex');
  if (!/^[0-9a-f]{64}$/.test(expected)) throw new InstallError(`berkas ${asset}.sha256 tidak valid`);
  if (expected !== actual) {
    throw new InstallError(`checksum ${asset} tidak cocok (diharapkan ${expected}, didapat ${actual}). Unduhan dibatalkan.`);
  }

  let lastErr;
  for (const dest of spots) {
    try {
      writeAtomic(dest, bin);
      if (!quiet) console.error(`zvx: terpasang di ${dest} (${(bin.length / 1048576).toFixed(1)} MB, checksum OK)`);
      return dest;
    } catch (e) {
      lastErr = e; // mis. folder paket tidak boleh ditulis → coba cache pengguna
    }
  }
  throw new InstallError(`tidak bisa menyimpan biner: ${lastErr && lastErr.message}`);
}

module.exports = { ensureBinary, InstallError, assetName, locations };
