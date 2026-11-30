import type { SshKey, SshTarget } from "$lib/api";

/** `git@host` or `git@host:2222`, as a terminal would name it. */
export function hostLabel(t: SshTarget): string {
  return `${t.user ?? "git"}@${t.host}${t.port ? `:${t.port}` : ""}`;
}

/** `id_ed25519` when it's free, else the first free `id_ed25519_<n>`. */
export function freeKeyName(keys: readonly SshKey[]): string {
  const taken = new Set(keys.map((k) => k.name.toLowerCase()));
  let name = "id_ed25519";
  for (let n = 2; taken.has(name); n++) {
    name = `id_ed25519_${n}`;
  }
  return name;
}

/** Keys gitgud can log in with on its own: an encrypted one needs the agent. */
export function usableKeys(keys: readonly SshKey[]): SshKey[] {
  return keys.filter((k) => !k.passphrase || k.loaded);
}

/** Where to paste a public key for hosts gitgud knows. */
export function addKeyPage(host: string): string | null {
  const h = host.toLowerCase();
  if (h === "github.com" || h === "ssh.github.com") {
    return "https://github.com/settings/ssh/new";
  }
  if (h === "bitbucket.org" || h === "ssh.bitbucket.org" || h === "altssh.bitbucket.org") {
    return "https://bitbucket.org/account/settings/ssh-keys/";
  }
  if (h === "gitlab.com") {
    return "https://gitlab.com/-/user_settings/ssh_keys";
  }
  return null;
}
