#!/usr/bin/env node
// Peluncur tipis: memastikan biner Rust ada (mengunduhnya saat pertama dijalankan),
// lalu menjalankannya dengan terminal yang sama.
'use strict';
const { spawnSync } = require('child_process');
const { ensureBinary, InstallError } = require('../lib/fetch-binary');

ensureBinary()
  .then((bin) => {
    const r = spawnSync(bin, process.argv.slice(2), { stdio: 'inherit' });
    if (r.error) {
      console.error(`zvx: gagal menjalankan biner: ${r.error.message}`);
      process.exit(1);
    }
    if (r.signal) process.kill(process.pid, r.signal);
    process.exit(r.status === null ? 1 : r.status);
  })
  .catch((e) => {
    console.error(`zvx: ${e instanceof InstallError ? e.message : e.stack || e}`);
    process.exit(1);
  });
