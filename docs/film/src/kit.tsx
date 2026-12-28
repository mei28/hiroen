import { loadFont } from "@remotion/fonts";
import { Easing, Img, interpolate, staticFile } from "remotion";
import take from "./take.json";

export const FRAME = 1080;

export const MONO = "HackGen Console NF";
export const FACE = "Figtree";
loadFont({ family: MONO, url: staticFile("fonts/HackGenConsoleNF-Regular.ttf"), weight: "400" });
loadFont({ family: MONO, url: staticFile("fonts/HackGenConsoleNF-Bold.ttf"), weight: "700" });
loadFont({ family: FACE, url: staticFile("fonts/Figtree.ttf"), weight: "300 900" });

/** The theme of the terminal. Each has a take of the same sitting. */
export type Ground = "light" | "dark";

/** 0 before `at`, 1 after `at + lasts`, eased in between. Times are in seconds. */
export const ramp = (time: number, at: number, lasts: number, easing = Easing.bezier(0.3, 0, 0.1, 1)) =>
  interpolate(time, [at, at + lasts], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing,
  });

export const mix = (from: number, to: number, share: number) => from + (to - from) * share;

/** One recorded screen of hiroen, as it is. */
export const Screen = ({ ground, index }: { ground: Ground; index: number }) => (
  <Img
    src={staticFile(`takes/${ground}/${String(index).padStart(2, "0")}.png`)}
    style={{ position: "absolute", left: 0, top: 0, ...take, maxWidth: "none" }}
  />
);
