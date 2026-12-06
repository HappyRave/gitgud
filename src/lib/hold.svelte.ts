import { held, FOLD_SLACK } from "./motion";

export class ReactiveHold {
  value = $state(false);

  constructor(below: number, size: () => number, slack = FOLD_SLACK) {
    this.value = held(false, size(), below, slack);
    $effect.pre(() => {
      this.value = held(this.value, size(), below, slack);
    });
  }
}
