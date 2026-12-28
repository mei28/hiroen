// The film: what hiroen does, one thing at a time. Two cuts of it share one recorded sitting.
import { AbsoluteFill, Easing, useCurrentFrame, useVideoConfig } from "remotion";
import { Commands, End, Nothing } from "./cards";
import { FRAME, type Ground, ramp } from "./kit";
import { Caption, type Focus, Key, MARGIN, palette, type Shot, Sitting, type Words } from "./stage";

/** The keys of sitting.tape, in the order they were pressed. */
const KEYS = ["↓", "→", "←", "Tab", "Tab", "Tab", "↓", "→", "→", "←", "←"];

type Span = { from: number; until: number };
export type Cut = {
  lasts: number;
  /** When each of KEYS is pressed. */
  presses: number[];
  /** On the light ground the sitting goes back to its first screen, hidden by the dark one, so that the film can loop. */
  rewinds?: number;
  /** The dark ground comes up from below and leaves at the top. */
  dark: Span;
  keys: Span[];
  shots: Shot[];
  focuses: Record<Ground, Focus[]>;
  words: Record<Ground, Words[]>;
  /** What is on the light ground. One that `pushes` moves the one before it out of the frame. */
  scenes: { at: number; shows: "commands" | "sitting" | "nothing" | "end"; pushes?: boolean }[];
};

// Rows of the recorded screens.
const CHANGES: [number, number] = [2, 5];
const COMMITS: [number, number] = [7, 12];
const BRANCHES: [number, number] = [14, 17];
const WORKTREES: [number, number] = [19, 21];
const CHANGED_LINE: [number, number] = [11, 12];
const ROOM_RS: [number, number] = [4, 4];
const TEA_CORNER: [number, number] = [21, 21];
const STEEP: [number, number] = [5, 5];

const WHOLE = { row: 0, columns: 70 };
const NEAR = { row: 0, columns: 63 };
const DIFF = { row: 0, columns: 45 };
const LIST = { row: 13.4, columns: 63 };

export const readme: Cut = {
  lasts: 14,
  presses: [3.6, 4.0, 6.25, 7.75, 7.93, 8.11, 8.5, 9.05, 10.15, 11.75, 12.05],
  rewinds: 9,
  dark: { from: 7.3, until: 13.28 },
  keys: [
    { from: 3.25, until: 6.9 },
    { from: 7.5, until: 12.35 },
  ],
  shots: [
    { at: 0, ...WHOLE },
    { at: 3.3, ...NEAR },
    { at: 4.05, ...DIFF, lasts: 0.8 },
    { at: 6.2, ...NEAR, lasts: 0.6 },
    { at: 7.7, ...LIST },
    { at: 9.05, ...NEAR, lasts: 0 },
    { at: 10.15, ...DIFF, lasts: 0.7 },
    { at: 11.7, ...WHOLE, lasts: 0.8 },
  ],
  focuses: {
    light: [
      { at: 0.75, rows: CHANGES },
      { at: 1.3, rows: COMMITS },
      { at: 1.85, rows: BRANCHES },
      { at: 2.4, rows: WORKTREES },
      { at: 3.0 },
      { at: 4.7, rows: CHANGED_LINE },
      { at: 6.25, cuts: true },
      { at: 6.45, rows: ROOM_RS },
      { at: 7.9 },
    ],
    dark: [
      { at: 8.45, rows: TEA_CORNER },
      { at: 9.05, cuts: true },
      { at: 10.6, rows: STEEP },
      { at: 11.75, cuts: true },
    ],
  },
  words: {
    light: [
      { at: -1, until: 3.15, text: "Your repo on one screen." },
      { at: 3.4, until: 6.05, text: "Read the diff in place." },
      { at: 6.3, until: 9, text: "Back to the same row." },
      { at: 9.1, text: "Your repo on one screen." },
    ],
    dark: [
      { at: 7.4, until: 11.6, text: "Peek into another worktree." },
      { at: 11.85, text: "It changes nothing." },
    ],
  },
  scenes: [{ at: 0, shows: "sitting" }],
};

export const social: Cut = {
  lasts: 28,
  presses: [8.95, 9.4, 12.1, 14.0, 14.2, 14.4, 14.9, 15.6, 17.0, 19.0, 19.4],
  dark: { from: 13.4, until: 20.8 },
  keys: [
    { from: 8.6, until: 12.8 },
    { from: 13.7, until: 19.8 },
  ],
  shots: [
    { at: 0, ...WHOLE },
    { at: 8.45, ...NEAR },
    { at: 9.45, ...DIFF, lasts: 0.8 },
    { at: 12.05, ...NEAR, lasts: 0.6 },
    { at: 13.95, ...LIST },
    { at: 15.6, ...NEAR, lasts: 0 },
    { at: 17.0, ...DIFF, lasts: 0.7 },
    { at: 18.95, ...WHOLE, lasts: 0.8 },
  ],
  focuses: {
    light: [
      { at: 5.1, rows: CHANGES },
      { at: 5.85, rows: COMMITS },
      { at: 6.6, rows: BRANCHES },
      { at: 7.35, rows: WORKTREES },
      { at: 8.1 },
      { at: 10.25, rows: CHANGED_LINE },
      { at: 12.1, cuts: true },
      { at: 12.3, rows: ROOM_RS },
      { at: 14.2 },
    ],
    dark: [
      { at: 14.85, rows: TEA_CORNER },
      { at: 15.6, cuts: true },
      { at: 17.5, rows: STEEP },
      { at: 19, cuts: true },
    ],
  },
  words: {
    light: [
      { at: 4.1, until: 8.3, text: "Your repo on one screen." },
      { at: 8.55, until: 11.9, text: "Read the diff in place." },
      { at: 12.15, text: "Back to the same row." },
    ],
    dark: [
      { at: 13.5, until: 18.85, text: "Peek into another worktree." },
      { at: 19.1, text: "You never left yours." },
    ],
  },
  scenes: [
    { at: 0, shows: "commands" },
    { at: 4.0, shows: "sitting", pushes: true },
    { at: 20.7, shows: "nothing" },
    { at: 24.0, shows: "end", pushes: true },
  ],
};

const push = Easing.bezier(0.75, 0, 0.1, 1);

export const Film = ({ cut }: { cut: Cut }) => {
  const time = useCurrentFrame() / useVideoConfig().fps;
  const pressed = cut.presses.filter((at) => at <= time).length;
  const next = cut.presses.findIndex((at) => time < at + 0.28);
  const press = Math.max(
    ...cut.presses.map((at) => ramp(time, at - 0.08, 0.08) * (1 - ramp(time, at + 0.1, 0.18))),
  );
  const showsKey = Math.max(
    ...cut.keys.map(({ from, until }) => ramp(time, from, 0.3) * (1 - ramp(time, until, 0.25))),
  );

  const sitting = (ground: Ground) => {
    const color = palette(ground);
    const isRewound = ground === "light" && cut.rewinds !== undefined && time >= cut.rewinds;
    return (
      <>
        <Sitting
          time={time}
          index={isRewound ? 0 : pressed}
          shots={cut.shots}
          focuses={cut.focuses[ground]}
          ground={ground}
        />
        <Caption time={time} words={cut.words[ground]} color={color.ink} />
        <div style={{ position: "absolute", right: MARGIN, bottom: MARGIN + 6, opacity: showsKey }}>
          <Key label={KEYS[next === -1 ? KEYS.length - 1 : next]} press={press} color={color} />
        </div>
      </>
    );
  };

  const light = palette("light");
  const comes = (index: number) => {
    const scene = cut.scenes[index];
    if (!scene) return 0;
    return scene.pushes ? ramp(time, scene.at, 0.65, push) : Number(time >= scene.at);
  };
  const [rises, leaves] = [ramp(time, cut.dark.from, 0.6, push), ramp(time, cut.dark.until, 0.6, push)];

  return (
    <AbsoluteFill style={{ background: light.ground }}>
      {cut.scenes.map(({ at, shows }, index) => {
        const y = (1 - comes(index) - comes(index + 1)) * FRAME;
        if (Math.abs(y) >= FRAME) return null;
        const card = { time: time - at, color: light };
        return (
          <AbsoluteFill key={at} style={{ transform: `translateY(${y}px)` }}>
            {shows === "sitting" ? sitting("light") : null}
            {shows === "commands" ? <Commands {...card} /> : null}
            {shows === "nothing" ? <Nothing {...card} /> : null}
            {shows === "end" ? <End {...card} /> : null}
          </AbsoluteFill>
        );
      })}
      {rises > 0 && leaves < 1 ? (
        <AbsoluteFill
          style={{
            background: palette("dark").ground,
            clipPath: `inset(${(1 - rises) * 100}% 0 ${leaves * 100}% 0)`,
          }}
        >
          {sitting("dark")}
        </AbsoluteFill>
      ) : null}
    </AbsoluteFill>
  );
};
