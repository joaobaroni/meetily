import { invoke } from '@tauri-apps/api/core';

/** Mirrors `NotionSettings` in src-tauri/src/notion/mod.rs. The integration secret never comes back to the UI. */
export interface NotionSettings {
  /** A secret and a destination are saved; meetings can be sent. */
  connected: boolean;
  /** `data_source` is a database, `page` a page; `null` when not connected. */
  parent_kind: 'data_source' | 'page' | null;
  /** The destination's title in Notion when it was connected. */
  parent_name: string;
  /** The link or ID that was pasted when connecting. */
  target: string;
  send_on_summary: boolean;
  include_transcript: boolean;
}

/** Result of sending one meeting. */
export interface NotionDelivery {
  page_url: string | null;
  /** The page was created without the transcript because Notion rejected it with the transcript. */
  transcript_omitted: boolean;
}

/** Payload of the `notion-delivery` event, emitted after a meeting is sent. */
export interface NotionDeliveryEvent extends NotionDelivery {
  meeting_id: string;
  /** Sent because a summary finished, not because the user pressed a button. */
  automatic: boolean;
  ok: boolean;
  error: string | null;
}

export const NOTION_DELIVERY_EVENT = 'notion-delivery';

export const DEFAULT_NOTION_SETTINGS: NotionSettings = {
  connected: false,
  parent_kind: null,
  parent_name: '',
  target: '',
  send_on_summary: true,
  include_transcript: true,
};

export async function getNotionSettings(): Promise<NotionSettings> {
  const saved = await invoke<Partial<NotionSettings> | null>('get_notion_settings');
  return { ...DEFAULT_NOTION_SETTINGS, ...(saved ?? {}) };
}

/**
 * Checks that the secret can see the database or page behind `target`, then saves both.
 * Pass an empty `token` to keep the saved secret and only change the destination.
 */
export function connectNotion(token: string, target: string): Promise<NotionSettings> {
  return invoke<NotionSettings>('connect_notion', { token: token.trim() || null, target });
}

export function setNotionOptions(sendOnSummary: boolean, includeTranscript: boolean): Promise<NotionSettings> {
  return invoke<NotionSettings>('set_notion_options', { sendOnSummary, includeTranscript });
}

/** Forgets the secret and the destination. Pages already in Notion are not touched. */
export function disconnectNotion(): Promise<NotionSettings> {
  return invoke<NotionSettings>('disconnect_notion');
}

/** Creates a Notion page for one meeting now. */
export function sendMeetingToNotion(meetingId: string): Promise<NotionDelivery> {
  return invoke<NotionDelivery>('send_meeting_to_notion', { meetingId });
}

/** What to tell the user after a page was created. */
export function notionSuccessMessage(delivery: NotionDelivery): string {
  return delivery.transcript_omitted
    ? 'Sent to Notion without the transcript: Notion did not accept it'
    : 'Meeting sent to Notion';
}
