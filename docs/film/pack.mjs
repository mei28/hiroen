// Turns the frames of VHS into a take: the screens hiroen came to rest on, in the order it showed them.
// hiroen has no animation, so a screen stays the same until the next key. The one exception is a diff, which
// appears a moment before its syntax colors do. Such a screen is left out and reported. The film decides how
// long a screen stays, and never which one follows. Stops when a tape does not give one screen per key.
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";

const KEYS = /^(Up|Down|Left|Right|Tab|Escape|Enter|Type)\b/;
const RESTS = 6; // frames of 1/30 s that a screen has to stay to count
const PRIVATE = /\/Users|\/private|\/home\/|[\w.+-]+@[\w-]+\.\w+/;

const keys = readFileSync("sitting.tape", "utf8").split("\n").filter((line) => KEYS.test(line));
const size = JSON.parse(readFileSync("src/take.json", "utf8"));

for (const ground of process.argv.slice(2)) {
  const from = `build/${ground}/frames`;
  const to = `public/takes/${ground}`;

  const text = readFileSync(`build/${ground}/screens.txt`, "utf8");
  const start = text.indexOf("ryokan  main");
  if (start === -1) throw new Error(`${ground}: hiroen is not on the screens`);
  const leak = text.slice(start).match(PRIVATE);
  if (leak) throw new Error(`${ground}: the screens show "${leak[0]}"`);

  const runs = [];
  for (const file of readdirSync(from).filter((file) => file.startsWith("frame-text-")).sort()) {
    const hash = createHash("sha256").update(readFileSync(`${from}/${file}`)).digest("hex");
    if (runs.at(-1)?.hash === hash) runs.at(-1).frames += 1;
    else runs.push({ hash, file, frames: 1 });
  }
  const screens = runs.filter((run) => run.frames >= RESTS);
  const passing = runs.filter((run) => run.frames < RESTS).map((run) => run.frames);
  if (screens.length !== keys.length + 1) {
    throw new Error(`${ground}: ${keys.length} keys but ${screens.length} screens. Look at ${from}`);
  }
  const png = readFileSync(`${from}/${screens[0].file}`);
  const [width, height] = [png.readUInt32BE(16), png.readUInt32BE(20)];
  if (width !== size.width || height !== size.height) {
    throw new Error(`${ground}: a screen is ${width}x${height}, and src/take.json says ${size.width}x${size.height}`);
  }

  rmSync(to, { recursive: true, force: true });
  mkdirSync(to, { recursive: true });
  screens.forEach(({ file }, index) => copyFileSync(`${from}/${file}`, `${to}/${String(index).padStart(2, "0")}.png`));
  console.log(ground, `${keys.length} keys, ${screens.length} screens,`,
    `left out ${passing.length} that stayed ${passing.join(", ") || 0} frames`);
}
