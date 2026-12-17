/** What kind of error it is, as Rust sorts them (`failure.rs`); `other` when its message says it all. */
export type FailureKind =
  | "cancelled"
  | "notDownloaded"
  | "notInVersion"
  | "notText"
  | "libraryDamaged"
  | "remoteAhead"
  | "pushRejected"
  | "signIn"
  | "sshAccess"
  | "indexLocked"
  | "refLocked"
  | "editsInTheWay"
  | "newFilesInTheWay"
  | "noIdentity"
  | "notARepo"
  | "detached"
  | "conflicts"
  | "noUpstream"
  | "unreachable"
  | "notFullyMerged"
  | "fileGone"
  | "unknownRevision"
  | "submoduleChanged"
  | "lfs"
  | "inProgress"
  | "nothingStaged"
  | "ownership"
  | "other";

/** An error as a command answers it. */
export interface WireFailure {
  kind: FailureKind;
  message: string;
  /** The files a switch would overwrite. */
  files?: string[];
  /** The host that couldn't be reached. */
  host?: string | null;
  /** The job it failed in, whose log tells more. */
  job?: number | null;
}

/** Any error the UI shows or acts on; as text it is its message alone. */
export class Failure extends Error {
  readonly kind: FailureKind;
  readonly files: string[];
  readonly host: string | null;
  readonly job: number | null;

  constructor(message: string, kind: FailureKind = "other", { files = [], host = null, job = null }: Pick<WireFailure, "files" | "host" | "job"> = {}) {
    super(message);
    this.kind = kind;
    this.files = files;
    this.host = host;
    this.job = job;
  }

  override toString() {
    return this.message;
  }
}

const isWire = (err: unknown): err is WireFailure => typeof err === "object" && err !== null && "kind" in err && "message" in err;

/** Whatever was thrown, as a `Failure`. */
export function failure(err: unknown): Failure {
  if (err instanceof Failure) {
    return err;
  }
  if (err instanceof Error) {
    return new Failure(err.message);
  }
  return isWire(err) ? new Failure(err.message, err.kind, err) : new Failure(String(err));
}

/** Why the `gitgud` protocol refused; it answers 424 when the LFS object isn't here. */
export async function refusal(res: Response): Promise<Failure> {
  const reason = (await res.text()) || `${res.status} ${res.statusText}`.trim();
  const kind = res.status === 424 ? "notDownloaded" : res.headers?.get("X-Gitgud-Error") === "notInVersion" ? "notInVersion" : "other";
  return new Failure(reason, kind);
}
