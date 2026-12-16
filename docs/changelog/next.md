Release and Dev channels: try test builds from Settings › Updates and come back to Release whenever you like, without losing anything. What's new now opens here after an update.

## Highlights

### Release and Dev channels

Dev builds come out whenever something is ready to try, often several a week. Pick **Dev** in Settings › Updates to get them; each card shows what that channel would give you before you switch. A dev build says so with an amber **dev** chip in the title bar; click it for the build's notes.

Going back is safe: choosing Release keeps the build you have until a release passes it, and **Go back to …** installs the release right away if you'd rather not wait. Your repos, Library and settings stay as they are either way.

### What's new

These notes now open as a tab after an update to a new release, with every earlier release beside them. On Dev, the builds since the last release are listed too.

### Switch branches faster

Click the branch in the toolbar, or press **Ctrl+Shift+K**, for a searchable list of branches. If your changes block the switch, **Stash and switch** puts them aside, and gitgud reminds you of them when you come back.

### Text size

Make everything larger or smaller, from 90 to 150 %, in Settings › Appearance or with **Ctrl +**, **Ctrl −** and **Ctrl+0**.

### Clearer menus

Every row now has a right-click menu. Menus name the branch or file once, group their entries, and say why something can't be done right now.

### Previews with nothing in the way

A preview's controls are in its bar instead of floating over the picture, and what changed is next to the file's name. One button makes it wide, then full window.

### Also new

- A file's history shows what each version changed.
- Click **+N** on a commit to see all its branches and tags.
- Merging by property only boxes the values you still have to pick.
- The undo history takes far less disk space, at most 500 MB per repository.
- Undo tells you which file another program is using instead of stopping halfway.
- A file you save while gitgud is staging no longer goes missing from the list.
- You can stage and commit while LFS files download for your scenes.
- LFS files are recognised with git's own rules, and found in a custom LFS folder.
- Big repositories open faster, line counts update faster after a change, and long history plans are predicted faster.
- A Unity project in a subfolder no longer keeps gitgud refreshing.
- Shallow clones (made with `git clone --depth`) now open, and show more history once you fetch it.
- An agent's proposal that can't be read is listed with the reason, and can be removed.
- If one part of the window breaks, the rest keeps working and you can reload just that part.
