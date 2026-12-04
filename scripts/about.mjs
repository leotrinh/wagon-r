// Writes src-tauri/installer/ABOUT.txt (the installer's License page) from the
// template, with the version from tauri.conf.json. Runs before every build.
import fs from "node:fs";
const root = new URL("..", import.meta.url);
const conf = JSON.parse(fs.readFileSync(new URL("src-tauri/tauri.conf.json", root), "utf8").replace(/^\uFEFF/, ""));
const tpl = fs.readFileSync(new URL("src-tauri/installer/ABOUT.template.txt", root), "utf8");
const out = tpl.replaceAll("{{VERSION}}", conf.version).replaceAll("{{YEAR}}", String(new Date().getFullYear()));
fs.writeFileSync(new URL("src-tauri/installer/ABOUT.txt", root), out.replace(/\r?\n/g, "\r\n"));
console.log(`installer/ABOUT.txt -> version ${conf.version}`);
