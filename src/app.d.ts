declare const __APP_VERSION__: string;

declare namespace App {
  interface Error {
    stack?: string;
  }
}

declare module "virtual:changelog" {
  const notes: import("./build/changelog.ts").Note[];
  export default notes;
}
