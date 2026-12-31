Release and Dev channels: try test builds from Settings › Updates and come back to Release whenever you like, without losing anything. What's new now opens here after an update.

## Highlights

### Release and Dev channels

Dev builds come out whenever something is ready to try, often several a week. Pick **Dev** in Settings › Updates to get them; each card shows what that channel would give you before you switch. A dev build says so with an amber **dev** chip in the title bar; click it for the build's notes.

Going back is safe: choosing Release keeps the build you have until a release passes it, and **Downgrade to …** installs the release right away if you'd rather not wait. Your repos, Library and settings stay as they are either way.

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

### A livelier stats corner

CPU, memory, network and caches each have a small graph at the bottom right. Click one for the last hour, what your repo downloaded and uploaded today and over 30 days, and what gitgud was doing at each spike. Right-click to choose which stats show.

### What your repo is made of

The colour bar beside the stats shows your repo's languages. Click it for the full split, by code or by every kind of file, and to measure what ignored folders take on your disk.

### Also new

- A file's history shows what each version changed.
- Click **+N** on a commit to see all its branches and tags.
- Merging by property only boxes the values you still have to pick, and keeps the result in view in a small window.
- Small windows and large text fit: dialogs keep their buttons on screen, a commit's diff opens over its file list, and the smallest labels are bigger.
- The jobs panel opens beside your changes instead of over them, so **Commit** stays in reach.
- When **Commit** is greyed out, the line beside it says what's missing.
- In a picture conflict, **Keep this version** sits on each picture.
- Messages, hints and dialogs across the app are shorter and use standard git terms.
- The command palette no longer lists commands that only share scattered letters with what you type.
- The undo history takes far less disk space, at most 500 MB per repository.
- A commit that would undo someone's earlier commit, even just a few lines of it, is held until you confirm it, and names what it undoes. Approving a proposal asks too.
- When something changed your repo outside gitgud, the Undo button says so up front ("Can't undo: 84 commits since") instead of failing with an error. The op log shows where it happened and what you can still go back to.
- **Restore whole repo to…** checks every step before it changes anything, so it no longer stops halfway.
- Undo no longer moves a branch that is checked out in another worktree.
- Switching, pulling, merging and every other action that rewrites files now happens whole or not at all: if another program is using a file, gitgud names it and changes nothing. If a file gets locked midway and stays locked, gitgud says what it couldn't put back.
- Undo and redo no longer leave a file at the wrong version when both versions were written within the same second.
- Resetting to a newer commit offers a fast-forward, which updates your files too.
- Restoring only the files of a pull asks first, since the pulled commits stay.
- A file you save while gitgud is staging no longer goes missing from the list.
- You can stage and commit while LFS files download for your scenes.
- LFS files are recognised with git's own rules, and found in a custom LFS folder.
- A repository opens on its history at once and reads your changes right after. At launch, last session's other tabs open in the background, one at a time.
- Big repositories open faster, line counts update faster after a change, and long history plans are predicted faster.
- Staging, unstaging and discarding thousands of files, undoing a commit, and refreshing with many changes take about half the time. Unity scene and prefab diffs and merges are faster too.
- Huge conflicts, property lists and very long lines show their first part at once, say how much is hidden, and show more in a click.
- A Unity project in a subfolder no longer keeps gitgud refreshing.
- Shallow clones (made with `git clone --depth`) now open, and show more history once you fetch it.
- Approving an agent's proposal now stages its files and fills in the commit message, so you commit it yourself. Tick **Commit right away** to do both at once. Undoing an approval puts the proposal back in the Inbox.
- An agent's proposal that can't be read is listed with the reason, and can be removed.
- Updating works while an agent such as Claude is using `gitgud-cli`, instead of stopping on "Error opening file for writing".
- If one part of the window breaks, the rest keeps working and you can reload just that part.
