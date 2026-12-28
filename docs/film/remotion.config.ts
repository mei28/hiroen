import { Config } from "@remotion/cli/config";

// The headless shell that Remotion 4.0.551 downloads never draws a first frame on macOS 27.3: it does not call
// requestAnimationFrame, with any --gl. The Chrome of this machine does. Remotion gives it a profile of its own.
Config.setBrowserExecutable("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
Config.setChromeMode("chrome-for-testing");
Config.setVideoImageFormat("png");
Config.setCodec("h264");
Config.setCrf(18);
Config.setPixelFormat("yuv420p");
Config.setMuted(true);
Config.setOverwriteOutput(true);
