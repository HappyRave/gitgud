import { compare } from "../../scripts/release/semver.ts";

/** This build's version: `0.9.1`, or `0.9.2-dev.352` for a dev build. */
export const APP_VERSION: string = __APP_VERSION__;

export type Channel = "release" | "dev";

export const isDevVersion = (version: string) => /-dev\.\d+$/.test(version);

/** The channel this build came from. */
export const BUILD_CHANNEL: Channel = isDevVersion(APP_VERSION) ? "dev" : "release";

export { compare as compareVersions };
