"use client";

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { Loader2, NotebookPen } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { errorMessage } from '@/lib/errors';
import {
  getNotionSettings,
  NOTION_DELIVERY_EVENT,
  NotionDelivery,
  NotionDeliveryEvent,
  notionSuccessMessage,
  sendMeetingToNotion,
} from '@/lib/notion';

interface SendToNotionButtonProps {
  meetingId: string;
  /** Whether there is something to send right now; the button is hidden otherwise. */
  canSend: boolean;
  /** The summary has edits that are not saved; Notion receives the saved version. */
  hasUnsavedChanges: boolean;
}

/** Confirms a created page, with a way to open it when Notion returned its link. */
function announce(delivery: NotionDelivery) {
  const url = delivery.page_url;
  const options = url
    ? { action: { label: 'Open', onClick: () => void invoke('open_external_url', { url }).catch(console.error) } }
    : undefined;
  if (delivery.transcript_omitted) toast.warning(notionSuccessMessage(delivery), options);
  else toast.success(notionSuccessMessage(delivery), options);
}

/**
 * Creates a Notion page for this meeting. Renders nothing until Notion is connected in Settings.
 * Stays mounted while the meeting is open so that automatic deliveries, which happen right after
 * a summary finishes, are reported even while the button is hidden.
 */
export function SendToNotionButton({ meetingId, canSend, hasUnsavedChanges }: SendToNotionButtonProps) {
  const [connected, setConnected] = useState(false);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getNotionSettings()
      .then((settings) => {
        if (!cancelled) setConnected(settings.connected);
      })
      .catch((error) => console.error('Failed to load Notion settings:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!connected) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    listen<NotionDeliveryEvent>(NOTION_DELIVERY_EVENT, (event) => {
      const delivery = event.payload;
      // Manual sends are reported by the button itself.
      if (!delivery.automatic || delivery.meeting_id !== meetingId) return;
      if (delivery.ok) announce(delivery);
      else toast.error(`Notion: ${delivery.error ?? 'the page could not be created'}`);
    })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch((error) => console.error('Failed to listen for Notion deliveries:', error));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [connected, meetingId]);

  if (!connected || !canSend) return null;

  const send = async () => {
    setSending(true);
    try {
      announce(await sendMeetingToNotion(meetingId));
    } catch (error) {
      toast.error(errorMessage(error, 'Failed to send to Notion'));
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="flex-shrink-0">
      <Button
        variant="outline"
        size="sm"
        title={
          hasUnsavedChanges
            ? 'Create a Notion page from the last saved summary and the transcript (save first to include your edits)'
            : 'Create a Notion page with the summary and transcript'
        }
        onClick={() => void send()}
        disabled={sending}
        className="cursor-pointer"
      >
        {sending ? <Loader2 className="animate-spin" /> : <NotebookPen />}
        <span className="hidden @[40rem]:inline">{sending ? 'Sending...' : 'Send to Notion'}</span>
      </Button>
    </div>
  );
}
