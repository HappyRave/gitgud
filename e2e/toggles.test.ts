import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

test("a toggle just clicked shows as selected while the pointer stays on it", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").commitAll("first").write("a.txt", "b\n");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  const view = (name: string) => page.getByRole("radiogroup", { name: /view/i }).getByRole("radio", { name });
  await view("List").waitFor({ timeout: 10_000 });
  const background = (name: string) => view(name).evaluate((b) => getComputedStyle(b).backgroundColor);

  await page.mouse.move(1, 1);
  const selected = await background("List");
  await view("Tree").hover();
  const hovered = await background("Tree");
  assert.notEqual(hovered, selected);

  await view("Tree").click();
  await page.waitForFunction(() => !document.querySelector(".ripple"));
  assert.equal(await view("Tree").getAttribute("aria-checked"), "true");
  assert.equal(await background("Tree"), selected, "the clicked toggle under the pointer looks unselected");

  // The one deselected fades out over a few frames; the one selected took its colour at once.
  const fade = (name: string) =>
    view(name).evaluate((b) => {
      const s = getComputedStyle(b);
      const props = s.transitionProperty.split(", ");
      const i = props.indexOf("background-color");
      return i < 0 ? 0 : parseFloat(s.transitionDuration.split(", ")[i]);
    });
  assert.ok((await fade("List")) > 0, "the deselected toggle snaps out");
  assert.equal(await fade("Tree"), 0);
});
