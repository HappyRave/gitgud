import type { ImageAt } from "$lib/images";
import type { ModelSide } from "$lib/model/open";

/** One of the files picked for a side-by-side compare, at the version its list shows. */
export interface PickedFile {
  path: string;
  at: ImageAt;
}

const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** Each file's name, or its whole path where two picked files share a name. */
export function fileLabels(files: PickedFile[]): string[] {
  const names = files.map((f) => fileName(f.path));
  return files.map((f, i) => (names.indexOf(names[i]) === names.lastIndexOf(names[i]) ? names[i] : f.path));
}

/** The viewer's two sides: the first picked file against file `other`. */
export function compareSides(files: PickedFile[], other: number): { before: ModelSide; after: ModelSide } {
  const labels = fileLabels(files);
  const side = (i: number): ModelSide => ({ label: labels[i], at: files[i].at, path: files[i].path });
  return { before: side(0), after: side(other) };
}
