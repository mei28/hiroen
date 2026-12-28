// The stage of the film: one flat ground in the color of the terminal, so that the recorded screen of hiroen has no
// edge and stands on it like type. Ink, paper and gray, and the vermilion of the selected row.
import { Fragment, type ReactNode } from "react";
import { Easing } from "remotion";
import { FACE, FRAME, type Ground, mix, ramp, Screen } from "./kit";
import take from "./take.json";

export const SHU = "#ea3f24";
export const palette = (ground: Ground) => ({
  ground: ground === "light" ? "#f7f6f2" : "#14120f", // the background in themes/
  ink: ground === "light" ? "#17140f" : "#f4f1ea",
  gray: ground === "light" ? "#78726b" : "#a39c92",
  key: ground === "light" ? "#ffffff" : "#2b2824",
  edge: ground === "light" ? "#dcd8cf" : "#0a0908",
});
export type Palette = ReturnType<typeof palette>;

export const MARGIN = 60;
/** Where the screen begins, below the words. */
const TOP = 196;

/** Where rows and columns are on a recorded screen, in its own pixels. */
const COLUMN = 50;
const ROW = 124;
const TEXT = 135; // the left edge of the headings
const rowAt = (row: number) => (take.height - 25 * ROW) / 2 + ROW * row;

/** The camera: which row is at the top, and how many columns span the frame. With `lasts: 0` it is there at once. */
export type Shot = { at: number; row: number; columns: number; lasts?: number };
type View = { row: number; zoom: number };
const glide = Easing.bezier(0.6, 0, 0.08, 1);

export const camera = (time: number, shots: Shot[]): View => {
  const index = Math.max(
    0,
    shots.findLastIndex((shot) => shot.at <= time),
  );
  const shot = shots[index];
  const zoom = FRAME / (shot.columns * COLUMN);
  if (index === 0) return { row: shot.row, zoom };
  const from = camera(shot.at, shots.slice(0, index));
  const share = shot.lasts === 0 ? 1 : ramp(time, shot.at, shot.lasts ?? 0.7, glide);
  return {
    row: mix(from.row, shot.row, share),
    zoom: Math.exp(mix(Math.log(from.zoom), Math.log(zoom), share)),
  };
};

/** The rows that stay in full ink while the others fade. Without `rows` nothing fades. One that `cuts` takes no time:
 *  it goes with a key that changes the screen, whose rows are others. */
export type Focus = { at: number; rows?: [number, number]; cuts?: boolean };
/** The rows in focus now and just before, with how much each of the two veils what is outside of it. */
const veils = (time: number, focuses: Focus[]) => {
  const index = focuses.findLastIndex((focus) => focus.at <= time);
  if (index < 0) return [];
  const share = focuses[index].cuts ? 1 : ramp(time, focuses[index].at, 0.3, Easing.linear);
  return [
    { rows: focuses[index].rows, veil: share },
    { rows: focuses[index - 1]?.rows, veil: 1 - share },
  ].flatMap(({ rows, veil }) => (rows && veil > 0 ? [{ rows, veil }] : []));
};

/** The recorded screen, as hiroen drew it. */
export const Sitting = ({
  time,
  index,
  shots,
  focuses,
  ground,
}: {
  time: number;
  index: number;
  shots: Shot[];
  focuses: Focus[];
  ground: Ground;
}) => {
  const { row, zoom } = camera(time, shots);
  const color = palette(ground).ground;
  const cover = (top: number, height: number, opacity: number) => (
    <div
      style={{
        position: "absolute",
        left: 0,
        top,
        width: take.width,
        height,
        background: color,
        opacity: 0.78 * opacity,
      }}
    />
  );
  return (
    <div
      style={{
        position: "absolute",
        left: 0,
        top: TOP - 12,
        width: FRAME,
        height: FRAME - TOP + 12,
        overflow: "hidden",
      }}
    >
      <div
        style={{
          position: "absolute",
          transformOrigin: "0 0",
          transform: `translate(${MARGIN - TEXT * zoom}px, ${12 - rowAt(row) * zoom}px) scale(${zoom})`,
        }}
      >
        <Screen ground={ground} index={index} />
        {veils(time, focuses).map(({ rows: [first, last], veil }) => (
          <Fragment key={first}>
            {cover(0, rowAt(first), veil)}
            {cover(rowAt(last + 1), take.height - rowAt(last + 1), veil)}
          </Fragment>
        ))}
      </div>
    </div>
  );
};

/** One line that comes up from behind an edge and leaves the same way. */
export const Rise = ({
  time,
  at,
  until = 99,
  children,
}: {
  time: number;
  at: number;
  until?: number;
  children: ReactNode;
}) => {
  if (time < at || time > until + 0.4) return null;
  const y =
    mix(110, 0, ramp(time, at, 0.55, Easing.bezier(0.1, 0.8, 0.15, 1))) -
    110 * ramp(time, until, 0.3, Easing.bezier(0.7, 0, 0.9, 0.4));
  return (
    <div style={{ overflow: "hidden", padding: "0.06em 0 0.2em", marginBottom: "-0.2em" }}>
      <div style={{ transform: `translateY(${y}%)` }}>{children}</div>
    </div>
  );
};

export const face = (size: number, weight = 800) =>
  ({ font: `${weight} ${size}px/1.08 "${FACE}"`, letterSpacing: "-0.035em", whiteSpace: "nowrap" }) as const;

export type Words = { at: number; until?: number; text: string };
export const Caption = ({ time, words, color }: { time: number; words: Words[]; color: string }) => (
  <>
    {words.map(({ at, until, text }) => (
      <div key={at} style={{ position: "absolute", left: MARGIN, top: 70, ...face(74), color }}>
        <Rise time={time} at={at} until={until}>
          {text}
        </Rise>
      </div>
    ))}
  </>
);

/** A key. It turns to ink while it is down. */
export const Key = ({
  label,
  press,
  side = 148,
  color,
}: {
  label: string;
  press: number;
  side?: number;
  color: Palette;
}) => {
  const isDown = press > 0.4;
  const depth = side * 0.06;
  return (
    <div
      style={{
        width: side,
        height: side,
        borderRadius: side * 0.23,
        display: "grid",
        placeItems: "center",
        ...face(side * (label.length > 1 ? 0.3 : 0.46)),
        color: isDown ? color.ground : color.ink,
        background: isDown ? color.ink : color.key,
        boxShadow: `0 ${mix(depth, 0, press)}px 0 ${color.edge}, 0 0 0 2px ${color.edge}, 0 ${mix(side * 0.16, side * 0.06, press)}px ${side * 0.24}px rgba(0, 0, 0, .12)`,
        transform: `translateY(${mix(0, depth, press)}px)`,
      }}
    >
      {label}
    </div>
  );
};

/** The name. The dot of its i is the sun that the window looks at. */
export const Wordmark = ({ size, color }: { size: number; color: string }) => (
  <span style={{ ...face(size, 900), lineHeight: 1, letterSpacing: "-0.045em", color }}>
    h
    <span style={{ position: "relative" }}>
      ı
      <span
        style={{
          position: "absolute",
          left: "50%",
          top: "0.235em",
          width: "0.235em",
          height: "0.235em",
          marginLeft: "-0.14em",
          borderRadius: "50%",
          background: SHU,
        }}
      />
    </span>
    roen
  </span>
);
