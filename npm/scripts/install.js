#!/usr/bin/env node
// Mengunduh biner `zvx` yang sesuai dari GitHub Release dan memverifikasi SHA-256-nya.
'use strict';
const fs = require('fs');
const path = require('path');
const http = require('http');
const https = require('https');
const crypto = require('crypto');
const pkg = require('../package.json');

const REPO = process.env.ZVX_REPO || 'zyvex-star/zvx-cli';
const BASE = (process.env.ZVX_DOWNLOAD_BASE || `https://github.com/${REPO}/releases/download/v${pkg.version}`).replace(/\/$/, '');
// Termux melaporkan process.platform = "android"
const ASSETS = {
  'linux-x64': 'zvx-linux-x86_64',
  'linux-arm64': 'zvx-linux-arm64',
  'android-arm64': 'zvx-android-arm64',
};

function fail(msg) {
  console.error(`zvx: ${msg}`);
  process.exit(1);
}

function get(url, redirects = 5) {
  return new Promise((resolve, reject) => {
    const client = url.startsWith('https:') ? https : http;
    const req = client.get(url, { headers: { 'User-Agent': `zvx-cli-installer/${pkg.version}` } }, (res) => {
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

async function main() {
  if (process.env.ZVX_SKIP_DOWNLOAD === '1') return;
  const key = process.env.ZVX_PLATFORM || `${process.platform}-${process.arch}`;
  const asset = ASSETS[key];
  if (!asset) {
    fail(
      `platform "${key}" belum didukung (macOS dan Windows: coming soon).\n` +
        `Alternatif: pasang dari sumber dengan Rust:  cargo install --git https://github.com/${REPO}`
    );
  }
  let bin, sumText;
  try {
    [bin, sumText] = await Promise.all([get(`${BASE}/${asset}`), get(`${BASE}/${asset}.sha256`)]);
  } catch (e) {
    fail(`gagal mengunduh ${asset}: ${e.message}\nPastikan Release v${pkg.version} berisi ${asset} dan ${asset}.sha256 (${BASE}).`);
  }
  const expected = sumText.toString().trim().split(/\s+/)[0].toLowerCase();
  const actual = crypto.createHash('sha256').update(bin).digest('hex');
  if (!/^[0-9a-f]{64}$/.test(expected)) fail(`berkas ${asset}.sha256 tidak valid`);
  if (expected !== actual) fail(`checksum ${asset} tidak cocok (diharapkan ${expected}, didapat ${actual}). Unduhan dibatalkan.`);

  const dest = path.join(__dirname, '..', 'bin', 'zvx-bin');
  const tmp = dest + '.tmp';
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.writeFileSync(tmp, bin, { mode: 0o755 });
  fs.chmodSync(tmp, 0o755);
  fs.renameSync(tmp, dest);
  console.log(`zvx ${pkg.version} terpasang (${asset}, ${(bin.length / 1048576).toFixed(1)} MB, checksum OK)`);
}

main().catch((e) => fail(e.message));
