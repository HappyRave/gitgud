declare const __APP_VERSION__: string;

declare module "virtual:changelog" {
  const notes: import("./build/changelog.ts").Note[];
  export default notes;
}
