"use client";

import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { Loader2, Send } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { errorMessage } from '@/lib/errors';
import {
  getWebhookPreferences,
  sendMeetingToWebhook,
  WEBHOOK_DELIVERY_EVENT,
  WebhookDelivery,
} from '@/lib/webhook';

interface SendToWebhookButtonProps {
  meetingId: string;
  /** Whether there is something to send right now; the button is hidden otherwise. */
  canSend: boolean;
  /** The summary has edits that are not saved; the webhook receives the saved version. */
  hasUnsavedChanges: boolean;
}

/**
 * Sends this meeting to the webhook saved in Settings. Renders nothing until a webhook URL is
 * saved. Stays mounted while the meeting is open so that automatic deliveries, which happen
 * right after a summary finishes, are reported even while the button is hidden.
 */
export function SendToWebhookButton({ meetingId, canSend, hasUnsavedChanges }: SendToWebhookButtonProps) {
  const [configured, setConfigured] = useState(false);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getWebhookPreferences()
      .then((preferences) => {
        if (!cancelled) setConfigured(preferences.url.trim() !== '');
      })
      .catch((error) => console.error('Failed to load webhook settings:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!configured) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    listen<WebhookDelivery>(WEBHOOK_DELIVERY_EVENT, (event) => {
      const delivery = event.payload;
      // Manual sends are reported by the button itself.
      if (!delivery.automatic || delivery.meeting_id !== meetingId) return;
      if (delivery.ok) toast.success('Meeting sent to webhook');
      else toast.error(`Webhook: ${delivery.error ?? 'delivery failed'}`);
    })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch((error) => console.error('Failed to listen for webhook deliveries:', error));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [configured, meetingId]);

  if (!configured || !canSend) return null;

  const send = async () => {
    setSending(true);
    try {
      await sendMeetingToWebhook(meetingId);
      toast.success(hasUnsavedChanges ? 'Sent the last saved version to webhook' : 'Meeting sent to webhook');
    } catch (error) {
      toast.error(errorMessage(error, 'Failed to send to webhook'));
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
            ? 'Send the last saved summary and the transcript to your webhook (save first to include your edits)'
            : 'Send the summary and transcript to your webhook'
        }
        onClick={() => void send()}
        disabled={sending}
        className="cursor-pointer"
      >
        {sending ? <Loader2 className="animate-spin" /> : <Send />}
        <span className="hidden @[40rem]:inline">{sending ? 'Sending...' : 'Send to webhook'}</span>
      </Button>
    </div>
  );
}
