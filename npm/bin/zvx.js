#!/usr/bin/env node
// Peluncur tipis: menjalankan biner Rust `zvx-bin` dengan terminal yang sama.
'use strict';
const { spawnSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const bin = path.join(__dirname, 'zvx-bin');
if (!fs.existsSync(bin)) {
  console.error('zvx: biner belum terpasang. Coba: npm rebuild zvx-cli  (atau pasang ulang paketnya)');
  process.exit(1);
}
const r = spawnSync(bin, process.argv.slice(2), { stdio: 'inherit' });
if (r.error) {
  console.error(`zvx: gagal menjalankan biner: ${r.error.message}`);
  process.exit(1);
}
if (r.signal) process.kill(process.pid, r.signal);
process.exit(r.status === null ? 1 : r.status);
