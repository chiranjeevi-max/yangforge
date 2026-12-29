import { ApiError, type ApiClient, type StreamCallbacks } from "../api/client.ts";
import type { HealthInfo, SubscribeRequest, SubscribeResponse } from "../api/types";

function onAbort(signal: AbortSignal, release: () => void): void {
  if (signal.aborted) {
    release();
  } else {
    signal.addEventListener("abort", release, { once: true });
  }
}

// Stop has already aborted the session. Each DELETE needs its own deadline
// and must keep targeting the original id if a new stream starts.
async function releaseSubscription(api: ApiClient, id: string): Promise<void> {
  for (const delay of [0, 250, 1_000]) {
    if (delay > 0) await new Promise<void>((resolve) => setTimeout(resolve, delay));
    const attempt = new AbortController();
    const timer = setTimeout(() => attempt.abort(), 3_000);
    try {
      await api.cancelSubscription(id, attempt.signal);
      return;
    } catch (error) {
      const transient = error instanceof ApiError &&
        (error.code === "NETWORK" || [408, 502, 503, 504].includes(error.status));
      if (!attempt.signal.aborted && !transient) return;
    } finally {
      clearTimeout(timer);
    }
  }
}

/** Own the server subscription and its reader from Start through Stop. */
export async function openTelemetry(
  api: ApiClient,
  request: SubscribeRequest,
  signal: AbortSignal,
  ready: (subscription: SubscribeResponse, health: HealthInfo | null) => StreamCallbacks,
): Promise<void> {
  const health = api.getHealth(signal).catch(() => null);
  // Let the POST finish even after Stop so we can release the id it allocates.
  const subscription = await api.subscribe(request);
  const id = subscription.subscription;
  onAbort(signal, () => {
    void releaseSubscription(api, id);
  });
  const info = await health;
  signal.throwIfAborted();
  const callbacks = ready(subscription, info);
  signal.throwIfAborted();
  const reader = api.openStream(id, {
    onEvents(events) {
      if (!signal.aborted) callbacks.onEvents(events);
    },
    onStatus(status) {
      if (!signal.aborted) callbacks.onStatus(status);
    },
    onClose(close) {
      if (!signal.aborted) callbacks.onClose(close);
    },
    onOverflow(dropped) {
      if (!signal.aborted) callbacks.onOverflow(dropped);
    },
  });
  onAbort(signal, () => reader.close());
}
