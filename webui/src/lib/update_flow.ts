import type { UpdateState } from './types';

export interface UpdateFlowSnapshot {
  state: UpdateState | null;
  loading: boolean;
  submitting: boolean;
  error: string;
  confirmInstall: boolean;
}

export interface UpdateFlowDeps {
  rpc: <T>(method: string, params?: Record<string, unknown>) => Promise<T>;
  onChange: (snapshot: UpdateFlowSnapshot) => void;
  scheduleTimeout: (fn: () => void, ms: number) => unknown;
  clearScheduledTimeout: (handle: unknown) => void;
  pollIntervalMs?: number;
}

export function createUpdateFlow(deps: UpdateFlowDeps) {
  const pollIntervalMs = deps.pollIntervalMs ?? 200;

  let state: UpdateState | null = null;
  let loading = false;
  let submitting = false;
  let error = '';
  let confirmInstall = false;

  let isOpen = false;
  let sessionId = 0;
  let stateSeq = 0;
  let timer: unknown = null;

  function emit() {
    deps.onChange({
      state,
      loading,
      submitting,
      error,
      confirmInstall,
    });
  }

  function stopPolling() {
    if (timer !== null) {
      deps.clearScheduledTimeout(timer);
      timer = null;
    }
  }

  function schedulePoll(sid: number, next: UpdateState) {
    stopPolling();
    if (!isOpen || sid !== sessionId || !next.busy) {
      return;
    }
    timer = deps.scheduleTimeout(() => {
      timer = null;
      void fetchState(sid);
    }, pollIntervalMs);
  }

  async function fetchState(sid = sessionId) {
    if (!isOpen || sid !== sessionId) return;
    const seq = ++stateSeq;
    if (!state) {
      loading = true;
      emit();
    }
    try {
      const next = await deps.rpc<UpdateState>('update_state');
      if (!isOpen || sid !== sessionId || seq !== stateSeq) return;
      state = next;
      error = '';
      emit();
      schedulePoll(sid, next);
    } catch (err) {
      if (!isOpen || sid !== sessionId || seq !== stateSeq) return;
      stopPolling();
      error = err instanceof Error ? err.message : String(err);
      emit();
    } finally {
      if (seq === stateSeq) {
        loading = false;
        emit();
      }
    }
  }

  function open() {
    isOpen = true;
    sessionId += 1;
    stopPolling();
    error = '';
    confirmInstall = false;
    submitting = false;
    emit();
    void fetchState(sessionId);
  }

  function close() {
    const wasBusy = Boolean(state?.busy);
    isOpen = false;
    sessionId += 1;
    stateSeq += 1;
    stopPolling();
    submitting = false;
    confirmInstall = false;
    loading = false;
    if (wasBusy) {
      state = null;
      emit();
      void deps.rpc('update_cancel').catch(() => {});
    } else {
      emit();
    }
  }

  async function runAction(
    method: 'update_set_channel' | 'update_check' | 'update_download',
    params?: Record<string, unknown>,
  ) {
    if (!state || state.busy || submitting) return;
    const sid = sessionId;
    const seq = ++stateSeq;
    stopPolling();
    submitting = true;
    error = '';
    confirmInstall = false;
    emit();
    try {
      const next = await deps.rpc<UpdateState>(method, params);
      if (!isOpen || sid !== sessionId || seq !== stateSeq) return;
      state = next;
      emit();
      schedulePoll(sid, next);
    } catch (err) {
      if (!isOpen || sid !== sessionId || seq !== stateSeq) return;
      error = err instanceof Error ? err.message : String(err);
      emit();
    } finally {
      if (seq === stateSeq) {
        submitting = false;
        emit();
      }
    }
  }

  function setChannel(channel: 'stable' | 'beta', repair = false) {
    return runAction('update_set_channel', { channel, repair });
  }

  function startCheck() {
    return runAction('update_check');
  }

  function startDownload() {
    return runAction('update_download');
  }

  function setConfirmInstall(value: boolean) {
    confirmInstall = value;
    emit();
  }

  async function runInstall() {
    if (submitting) return;
    const sid = sessionId;
    submitting = true;
    error = '';
    emit();
    try {
      await deps.rpc('update_install');
    } catch (err) {
      if (!isOpen || sid !== sessionId) return;
      error = err instanceof Error ? err.message : String(err);
      emit();
    } finally {
      if (isOpen && sid === sessionId) {
        submitting = false;
        emit();
      }
    }
  }

  function retry() {
    error = '';
    emit();
    void fetchState(sessionId);
  }

  return {
    open,
    close,
    fetchState,
    setChannel,
    startCheck,
    startDownload,
    setConfirmInstall,
    runInstall,
    retry,
  };
}
