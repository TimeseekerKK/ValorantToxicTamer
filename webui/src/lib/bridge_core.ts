export interface RpcMessage {
  id?: number;
  ok?: boolean;
  result?: unknown;
  error?: string;
}

interface PendingCall {
  resolve: (value: unknown) => void;
  reject: (reason?: unknown) => void;
  timer: ReturnType<typeof setTimeout> | null;
}

export interface RpcClientOptions {
  timeoutMs?: number;
  noTimeoutMethods?: string[];
}

export function createRpcClient<TEvent>(
  postMessage: (raw: string) => void,
  options: RpcClientOptions = {},
) {
  const defaultTimeoutMs = options.timeoutMs ?? 30_000;
  const noTimeoutMethods = new Set(options.noTimeoutMethods ?? ['import_txt_pick', 'open_native']);
  let nextId = 1;
  const pending = new Map<number, PendingCall>();
  const listeners = new Set<(ev: TEvent) => void>();

  function clearPending(id: number): PendingCall | undefined {
    const entry = pending.get(id);
    if (!entry) return undefined;
    pending.delete(id);
    if (entry.timer !== null) {
      clearTimeout(entry.timer);
    }
    return entry;
  }

  return {
    rpc<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
      const id = nextId++;
      return new Promise<T>((resolve, reject) => {
        const timeoutMs = noTimeoutMethods.has(method) ? 0 : defaultTimeoutMs;
        const timer =
          timeoutMs > 0
            ? setTimeout(() => {
                const entry = clearPending(id);
                entry?.reject(new Error(`请求超时：${method}`));
              }, timeoutMs)
            : null;
        pending.set(id, {
          resolve: resolve as (v: unknown) => void,
          reject,
          timer,
        });
        try {
          postMessage(JSON.stringify({ id, method, params }));
        } catch (err) {
          const entry = clearPending(id);
          entry?.reject(err instanceof Error ? err : new Error(String(err)));
        }
      });
    },
    handleMessage(msg: RpcMessage) {
      if (typeof msg.id !== 'number') return;
      const entry = clearPending(msg.id);
      if (!entry) return;
      if (msg.ok) {
        entry.resolve(msg.result);
      } else {
        entry.reject(new Error(msg.error || '操作失败'));
      }
    },
    onEvent(cb: (ev: TEvent) => void): () => void {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    emitEvent(ev: TEvent) {
      for (const cb of listeners) {
        try {
          cb(ev);
        } catch {
          // Isolate listener failures so other subscribers still receive events.
        }
      }
    },
    pendingCount(): number {
      return pending.size;
    },
    rejectAll(reason: Error) {
      for (const id of Array.from(pending.keys())) {
        const entry = clearPending(id);
        entry?.reject(reason);
      }
    },
  };
}
