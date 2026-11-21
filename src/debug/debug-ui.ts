// Debugging in the workbench: the debug actions (Shift+F9, F9, F8, F7,
// Shift+F8, Pause) and the execution line. Rust owns the session and sends
// `debug-event`s; this only forwards commands, remembers the last state to
// ignore keys that cannot apply, and draws the line the program stopped on.
import type { DocModel } from "../editor/doc-model";
import { commands, type DebugEvent, type KeyAction } from "../ipc/bindings";
import { errorMessage, type IpcResult, unwrap } from "../ipc/result";

export const DEBUG_ACTIONS: ReadonlySet<KeyAction> = new Set<KeyAction>([
  "debug",
  "resume",
  "stepOver",
  "stepInto",
  "stepOut",
  "pause",
]);

export interface DebugHost {
  notify(message: string): void;
  docs(): Iterable<DocModel>;
  /** Opens a file and puts the caret on a zero-based line; resolves once the document exists. */
  showLocation(path: string, line: number, column: number): Promise<void>;
  /** Starts a debug session for the selected configuration (trust, Run tab). */
  startDebug(): void;
  /** The session ended; the Run tab keeps its output. */
  sessionEnded(session: number): void;
}

type Phase = "none" | "running" | "paused";

export class DebugUi {
  private session: number | null = null;
  private phase: Phase = "none";
  /** `seq` of the last event applied (of `seqSession`): an older one arrives late and is dropped. */
  private lastSeq = 0;
  private seqSession = -1;
  private marked: DocModel | null = null;

  constructor(private readonly host: DebugHost) {}

  /** The live session, for the Stop action. */
  get activeSession(): number | null {
    return this.session;
  }

  /** A session was started (its events follow). */
  started(session: number): void {
    // Its events may have come before the answer to the start command.
    if (this.seqSession === session) return;
    this.session = session;
    this.phase = "running";
    this.clearLine();
  }

  /** Another project was opened. */
  reset(): void {
    this.session = null;
    this.phase = "none";
    this.clearLine();
  }

  run(action: KeyAction): void {
    switch (action) {
      case "debug":
        this.host.startDebug();
        return;
      case "resume":
        this.send(action, "paused", commands.debugResume);
        return;
      case "stepOver":
        this.send(action, "paused", commands.debugStepOver);
        return;
      case "stepInto":
        this.send(action, "paused", commands.debugStepInto);
        return;
      case "stepOut":
        this.send(action, "paused", commands.debugStepOut);
        return;
      case "pause":
        this.send(action, "running", commands.debugPause);
        return;
      default:
        return;
    }
  }

  /** Ends the live session (Stop while debugging); false when there is none. */
  stop(): boolean {
    const session = this.session;
    if (session === null) return false;
    void (async () => {
      try {
        unwrap(await commands.stopDebug(session));
      } catch (error: unknown) {
        this.host.notify(`Stop failed: ${errorMessage(error)}`);
      }
    })();
    return true;
  }

  onEvent(event: DebugEvent): void {
    if (event.session !== this.session && this.session !== null) return;
    this.session = event.session;
    if (this.seqSession !== event.session) {
      this.seqSession = event.session;
      this.lastSeq = 0;
    }
    if (event.seq <= this.lastSeq) return;
    this.lastSeq = event.seq;
    const kind = event.event;
    switch (kind.kind) {
      case "started":
      case "resumed":
        this.phase = "running";
        this.clearLine();
        return;
      case "paused": {
        this.phase = "paused";
        const frame = kind.frames[kind.selected];
        if (!frame) return;
        const { pathOrScript, line, column } = frame.location;
        // `node:fs` and `script 12` have no file to show.
        if (/^(node:|script )/.test(pathOrScript)) return;
        void this.show(event.session, pathOrScript, line, column);
        return;
      }
      case "ended":
        this.phase = "none";
        this.session = null;
        this.clearLine();
        if (kind.message) this.host.notify(kind.message);
        this.host.sessionEnded(event.session);
        return;
    }
  }

  private async show(session: number, path: string, line: number, column: number): Promise<void> {
    try {
      await this.host.showLocation(path, line, column);
    } catch (error: unknown) {
      this.host.notify(`Cannot show ${path}: ${errorMessage(error)}`);
      return;
    }
    // The program may have moved on while the file was opening.
    if (this.session !== session || this.phase !== "paused") return;
    const doc = [...this.host.docs()].find((d) => d.path === path);
    this.clearLine();
    if (!doc) return;
    doc.setExecutionLine(line);
    this.marked = doc;
  }

  private clearLine(): void {
    this.marked?.setExecutionLine(null);
    this.marked = null;
  }

  private send(
    action: KeyAction,
    needs: Phase,
    call: (session: number) => Promise<IpcResult<null>>,
  ): void {
    if (this.session === null) {
      this.host.notify("No debug session. Start one with Shift+F9.");
      return;
    }
    // A key that cannot apply (a step while running) is ignored, as in
    // other IDEs; Rust refuses it anyway.
    if (this.phase !== needs) return;
    const session = this.session;
    void (async () => {
      try {
        unwrap(await call(session));
      } catch (error: unknown) {
        this.host.notify(`${action}: ${errorMessage(error)}`);
      }
    })();
  }
}
