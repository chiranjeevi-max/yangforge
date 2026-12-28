import type { ApiClient, StreamCallbacks } from "../api/client";
import type { HealthInfo, SubscribeRequest, SubscribeResponse } from "../api/types";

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
  const cancel = (): void => {
    void api.cancelSubscription(id).catch(() => {
      // Expired subscriptions may already have been reaped.
    });
  };
  if (signal.aborted) {
    cancel();
    return;
  }
  signal.addEventListener("abort", cancel, { once: true });
  const info = await health;
  if (signal.aborted) {
    return;
  }
  const callbacks = ready(subscription, info);
  if (signal.aborted) {
    return;
  }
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
  if (signal.aborted) {
    reader.close();
  } else {
    signal.addEventListener("abort", () => reader.close(), { once: true });
  }
}
