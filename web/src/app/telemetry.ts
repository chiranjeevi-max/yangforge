import type { ApiClient, StreamCallbacks } from "../api/client";
import type { HealthInfo, SubscribeRequest, SubscribeResponse } from "../api/types";

function onAbort(signal: AbortSignal, release: () => void): void {
  if (signal.aborted) {
    release();
  } else {
    signal.addEventListener("abort", release, { once: true });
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
    void api.cancelSubscription(id).catch(() => undefined);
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
