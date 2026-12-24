// Puts the rhwp sources that crates/dw-convert links into .deps/rhwp.
//
// Cargo cannot take them as a git dependency at a reasonable cost: the repository is
// over 10 GB of history and documents. This fetches the one pinned commit and only the
// directories a build reads (tens of MB). The revision is crates/dw-convert/rhwp.rev.
//
//   node scripts/fetch-rhwp.mjs          fetch or move to the pinned revision
//   node scripts/fetch-rhwp.mjs --check  fail unless .deps/rhwp is at that revision
//
// Both fail when the revision is not the one the apps ship (the vendor note), so the
// two move together. Published sources come without the note; there the check is skipped.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const revision = readFileSync(join(root, "crates/dw-convert/rhwp.rev"), "utf8").trim();
const target = join(root, ".deps/rhwp");
const note = "apps/mobile/vendor/rhwp-core/DOORWEST.md";
if (existsSync(join(root, note)) && !readFileSync(join(root, note), "utf8").includes(revision.slice(0, 10))) {
  console.error(`crates/dw-convert/rhwp.rev (${revision.slice(0, 10)}) is not the build named in ${note}`);
  process.exit(1);
}
const url = "https://github.com/rchemist/rhwp";
const directories = ["assets", "crates", "saved", "src", "ttfs", "vendor"];

const git = (...args) =>
  execFileSync("git", ["-C", target, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();

const current = () => {
  if (!existsSync(join(target, ".git"))) return "";
  try {
    return git("rev-parse", "HEAD");
  } catch {
    return "";
  }
};

if (current() === revision && existsSync(join(target, "Cargo.toml"))) process.exit(0);
if (process.argv.includes("--check")) {
  console.error(`.deps/rhwp is not at ${revision}; run: node scripts/fetch-rhwp.mjs`);
  process.exit(1);
}
mkdirSync(target, { recursive: true });
if (!existsSync(join(target, ".git"))) {
  git("init", "--quiet");
  git("remote", "add", "origin", url);
  git("config", "core.autocrlf", "false");
}
git("sparse-checkout", "set", "--cone", ...directories);
git("fetch", "--quiet", "--depth", "1", "--filter=blob:none", "origin", revision);
git("checkout", "--quiet", "--detach", revision);
console.log(`rhwp ${revision.slice(0, 10)} ready in .deps/rhwp`);
