import { invoke } from '@tauri-apps/api/core';

/** Mirrors `WebhookPreferences` in src-tauri/src/webhook/mod.rs. */
export interface WebhookPreferences {
  /** Where meetings are sent. Empty means the webhook is off. */
  url: string;
  /** Send each meeting automatically when its summary finishes generating. */
  send_on_summary: boolean;
  /** Send the transcript along with the summary. */
  include_transcript: boolean;
}

/** Payload of the `webhook-delivery` event, emitted after a meeting is sent. */
export interface WebhookDelivery {
  meeting_id: string;
  /** Sent because a summary finished, not because the user pressed a button. */
  automatic: boolean;
  ok: boolean;
  error: string | null;
}

export const WEBHOOK_DELIVERY_EVENT = 'webhook-delivery';

export const DEFAULT_WEBHOOK_PREFERENCES: WebhookPreferences = {
  url: '',
  send_on_summary: true,
  include_transcript: true,
};

export async function getWebhookPreferences(): Promise<WebhookPreferences> {
  const saved = await invoke<Partial<WebhookPreferences> | null>('get_webhook_preferences');
  return { ...DEFAULT_WEBHOOK_PREFERENCES, ...(saved ?? {}) };
}

/** Saves the preferences and returns them as stored (the URL is trimmed). */
export function setWebhookPreferences(preferences: WebhookPreferences): Promise<WebhookPreferences> {
  return invoke<WebhookPreferences>('set_webhook_preferences', { preferences });
}

/** Sends a made-up sample meeting to `url`. Resolves with the HTTP status. */
export function sendWebhookTest(url: string, includeTranscript: boolean): Promise<number> {
  return invoke<number>('send_webhook_test', { url, includeTranscript });
}

/** Sends one meeting to the saved webhook URL now. Resolves with the HTTP status. */
export function sendMeetingToWebhook(meetingId: string): Promise<number> {
  return invoke<number>('send_meeting_to_webhook', { meetingId });
}
