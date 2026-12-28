import { Composition } from "remotion";
import { Film, readme, social } from "./Film";
import { FRAME } from "./kit";

// A WebP counts in milliseconds: at 50/3 frames a second each stays for 60 of them.
const README_FPS = 50 / 3;
const SOCIAL_FPS = 60;
const square = { width: FRAME, height: FRAME };

export const Root = () => (
  <>
    <Composition
      id="readme"
      component={Film}
      defaultProps={{ cut: readme }}
      {...square}
      fps={README_FPS}
      durationInFrames={Math.round(README_FPS * readme.lasts)}
    />
    <Composition
      id="social"
      component={Film}
      defaultProps={{ cut: social }}
      {...square}
      fps={SOCIAL_FPS}
      durationInFrames={SOCIAL_FPS * social.lasts}
    />
  </>
);
