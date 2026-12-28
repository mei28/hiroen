// The parts of the film that are type only: the commands before hiroen, what hiroen leaves alone, and the end.
import { Easing } from "remotion";
import { FACE, FRAME, mix, MONO, ramp } from "./kit";
import { Caption, face, Key, MARGIN, type Palette, Rise, SHU, Wordmark } from "./stage";

type Card = { time: number; color: Palette };

const COMMANDS = ["git status", "git log", "git branch", "git worktree list"];
const STARTS = [0.25, 0.85, 1.35, 1.95];
const PACE = 30; // letters a second
/** Four commands, typed one below the other, and the one word that takes their place. */
export const Commands = ({ time, color }: Card) => {
  const leaves = 2.95;
  const word = "hiroen";
  const typed = Math.floor((time - leaves - 0.25) * 16);
  const current = STARTS.findLastIndex((at) => at <= time);
  const cursor = (size: number) => (
    <span
      style={{
        display: "inline-block",
        width: size * 0.52,
        height: size * 1.02,
        marginLeft: size * 0.08,
        verticalAlign: "-0.16em",
        background: SHU,
      }}
    />
  );
  return (
    <>
      <Caption
        time={time}
        color={color.ink}
        words={[
          { at: 0.1, until: 2.8, text: "Four commands." },
          { at: 3.05, text: "Or one." },
        ]}
      />
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 330,
          font: `700 86px/1.62 "${MONO}"`,
          color: color.ink,
          whiteSpace: "pre",
        }}
      >
        {COMMANDS.map((command, index) => {
          const gone = ramp(time, leaves + index * 0.04, 0.35, Easing.bezier(0.7, 0, 0.9, 0.4));
          return (
            <div
              key={command}
              style={{
                transform: `translateX(${-gone * 1000}px)`,
                height: 139,
                opacity: index === current || time > 2.6 ? 1 : 0.32,
              }}
            >
              {command.slice(0, Math.max(0, Math.floor((time - STARTS[index]) * PACE)))}
              {index === current && time < leaves ? cursor(86) : null}
            </div>
          );
        })}
      </div>
      {typed >= 0 ? (
        <div
          style={{
            position: "absolute",
            left: MARGIN - 6,
            top: 470,
            font: `700 236px/1 "${MONO}"`,
            letterSpacing: "-0.02em",
            color: color.ink,
            whiteSpace: "pre",
          }}
        >
          {word.slice(0, typed)}
          {cursor(236)}
        </div>
      ) : null}
    </>
  );
};

const KEYS = ["↑", "↓", "←", "→", "Tab", "Enter", "Space", "g", "G", "y", "r", "Esc"];
/** Every key goes down, and the count stays where it is. */
export const Nothing = ({ time, color }: Card) => (
  <>
    <Caption time={time} color={color.ink} words={[{ at: 0.15, text: "It changes nothing." }]} />
    <div
      style={{
        position: "absolute",
        left: MARGIN - 14,
        top: 214,
        display: "flex",
        alignItems: "baseline",
        gap: 30,
        color: color.ink,
      }}
    >
      <span style={{ ...face(430, 900), lineHeight: 0.9 }}>0</span>
      <span style={face(74, 700)}>bytes changed</span>
    </div>
    <div
      style={{
        position: "absolute",
        left: MARGIN,
        top: 640,
        display: "grid",
        gridTemplateColumns: "repeat(6, 143px)",
        gap: "26px 20px",
      }}
    >
      {KEYS.map((label, index) => {
        const at = 0.55 + index * 0.12;
        return (
          <Key
            key={label}
            label={label}
            side={143}
            color={color}
            press={ramp(time, at, 0.07) * (1 - ramp(time, at + 0.16, 0.2))}
          />
        );
      })}
    </div>
    <div
      style={{
        position: "absolute",
        left: MARGIN,
        top: 984,
        font: `500 32px/1.3 "${FACE}"`,
        letterSpacing: "-0.01em",
        color: color.gray,
      }}
    >
      <Rise time={time} at={0.5}>
        A test presses every key, then compares the repo byte by byte.
      </Rise>
    </div>
  </>
);

/** The name, and what it means in a few lines: a window, and two chairs that face each other. */
export const End = ({ time, color }: Card) => {
  const sits = ramp(time, 0.15, 0.6, Easing.bezier(0.1, 0.8, 0.15, 1));
  const chair = (
    <g strokeLinecap="round" strokeLinejoin="round" stroke={color.ink} fill={color.ink}>
      <rect x="10" y="0" width="34" height="104" rx="15" stroke="none" transform="rotate(-8 27 52)" />
      <rect x="20" y="84" width="104" height="32" rx="14" stroke="none" />
      <path d="M 6 62 Q 60 50 122 62 M 8 62 L 20 164 M 120 62 L 126 164" fill="none" strokeWidth="10" />
    </g>
  );
  return (
    <>
      <svg
        viewBox="0 0 520 340"
        style={{ position: "absolute", left: MARGIN, top: 110, width: 520, height: 340, overflow: "visible" }}
      >
        <defs>
          <clipPath id="pane">
            <rect x="5" y="5" width="510" height="222" rx="18" />
          </clipPath>
        </defs>
        <circle cx="350" cy={mix(310, 126, ramp(time, 0.25, 1.1))} r="66" fill={SHU} clipPath="url(#pane)" />
        <rect x="5" y="5" width="510" height="222" rx="18" fill="none" stroke={color.ink} strokeWidth="10" />
        {/* It does not fade in: with an opacity, Chrome leaves the moving group out of a frame now and then. */}
        <g transform={`translate(0 ${mix(60, 0, sits)})`}>
          <g transform="translate(52 170)">{chair}</g>
          <g transform="translate(468 170) scale(-1 1)">{chair}</g>
          <path
            d="M 212 262 H 308 M 226 262 V 334 M 294 262 V 334"
            fill="none"
            stroke={color.ink}
            strokeWidth="10"
            strokeLinecap="round"
          />
          <path
            d="M 226 234 h 22 v 14 q 0 8 -8 8 h -6 q -8 0 -8 -8 z M 272 234 h 22 v 14 q 0 8 -8 8 h -6 q -8 0 -8 -8 z"
            fill={color.ink}
          />
        </g>
      </svg>
      <div style={{ position: "absolute", left: MARGIN - 10, top: 520 }}>
        <Rise time={time} at={0.15}>
          <Wordmark size={250} color={color.ink} />
        </Rise>
      </div>
      <div style={{ position: "absolute", left: MARGIN, top: 794, ...face(60, 700), color: color.ink }}>
        <Rise time={time} at={0.35}>
          Your git repo, with a view.
        </Rise>
      </div>
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 914,
          padding: "12px 34px 15px",
          borderRadius: 50,
          background: color.ink,
          color: color.ground,
          font: `400 40px/1.3 "${MONO}"`,
          opacity: ramp(time, 0.7, 0.3),
          maxWidth: FRAME,
        }}
      >
        nix run github:mei28/hiroen
      </div>
    </>
  );
};
