// Loads every tool module. Each module registers its tools with core.register().
// A module that fails to load is reported and skipped, so one broken tool cannot take the
// playground down.

const MODULES = [
  "./common.js",
  "./nes.js",
  "./gameboy.js",
  "./sms.js",
  "./genesis.js",
  "./amiga.js",
  "./gba.js",
  "./psx.js",
  "./gamecube.js",
  "./snes.js",
  "./saturn.js",
  "./dos.js",
];

export async function loadTools() {
  const failed = [];
  await Promise.all(MODULES.map(async (m) => {
    try { await import(m); } catch (e) { failed.push(`${m}: ${e.message}`); console.error(m, e); }
  }));
  return failed;
}
