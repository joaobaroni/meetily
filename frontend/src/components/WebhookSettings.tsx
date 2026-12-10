'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { Loader2, Send } from 'lucide-react';
import { Switch } from '@/components/ui/switch';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { errorMessage } from '@/lib/errors';
import {
  DEFAULT_WEBHOOK_PREFERENCES,
  getWebhookPreferences,
  sendWebhookTest,
  setWebhookPreferences,
  WebhookPreferences,
} from '@/lib/webhook';

export function WebhookSettings() {
  const [saved, setSaved] = useState<WebhookPreferences>(DEFAULT_WEBHOOK_PREFERENCES);
  const [draftUrl, setDraftUrl] = useState('');
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getWebhookPreferences()
      .then((preferences) => {
        if (cancelled) return;
        setSaved(preferences);
        setDraftUrl(preferences.url);
      })
      .catch((error) => console.error('Failed to load webhook settings:', error))
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const save = async (next: WebhookPreferences, success: string) => {
    setSaving(true);
    try {
      const stored = await setWebhookPreferences(next);
      setSaved(stored);
      setDraftUrl((current) => (current.trim() === stored.url ? stored.url : current));
      toast.success(success);
    } catch (error) {
      toast.error(errorMessage(error, 'Failed to save webhook settings'));
    } finally {
      setSaving(false);
    }
  };

  const saveUrl = () => {
    const url = draftUrl.trim();
    return save({ ...saved, url }, url ? 'Webhook URL saved' : 'Webhook turned off');
  };

  const sendTest = async () => {
    setTesting(true);
    try {
      const status = await sendWebhookTest(draftUrl, saved.include_transcript);
      toast.success(`Test delivered (HTTP ${status})`);
    } catch (error) {
      toast.error(errorMessage(error, 'The test could not be delivered'));
    } finally {
      setTesting(false);
    }
  };

  if (loading) {
    return (
      <div className="animate-pulse">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const urlChanged = draftUrl.trim() !== saved.url;
  const isOn = saved.url !== '';

  return (
    <div className="space-y-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Webhook</h3>
        <p className="text-sm text-gray-600">
          Send each meeting&apos;s summary and transcript to a URL you choose, for example a Zapier, Make or n8n
          webhook that creates a page in Notion. Nothing is sent until you save a URL.
        </p>
      </div>

      <div className="space-y-3 p-4 border rounded-lg">
        <label htmlFor="webhook-url" className="font-medium block">
          Webhook URL
        </label>
        <Input
          id="webhook-url"
          type="url"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://hooks.example.com/..."
          value={draftUrl}
          onChange={(event) => setDraftUrl(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && urlChanged && !saving) void saveUrl();
          }}
        />
        <div className="flex items-center gap-2 flex-wrap">
          <Button size="sm" onClick={() => void saveUrl()} disabled={saving || !urlChanged}>
            {saving ? <Loader2 className="animate-spin" /> : null}
            Save
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void sendTest()}
            disabled={testing || draftUrl.trim() === ''}
            title="Send a made-up sample meeting to this URL"
          >
            {testing ? <Loader2 className="animate-spin" /> : <Send />}
            Send test
          </Button>
          <span className="text-sm text-gray-600">
            {urlChanged ? 'Not saved yet' : isOn ? 'Webhook is on' : 'Webhook is off'}
          </span>
        </div>
        <p className="text-xs text-gray-500">
          The URL must start with https://. The test sends a sample meeting with the same fields as a real one, so
          you can map them in your automation. Clear the URL and save to turn the webhook off.
        </p>
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Send automatically when a summary is ready</div>
          <div className="text-sm text-gray-600">
            Each generated or regenerated summary is sent once. When off, use &quot;Send to webhook&quot; on a meeting.
          </div>
        </div>
        <Switch
          aria-label="Send automatically when a summary is ready"
          checked={saved.send_on_summary}
          onCheckedChange={(enabled) =>
            void save({ ...saved, send_on_summary: enabled }, enabled ? 'Automatic sending on' : 'Automatic sending off')
          }
          disabled={saving}
        />
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Include the transcript</div>
          <div className="text-sm text-gray-600">
            Send the full transcript with speaker names along with the summary
          </div>
        </div>
        <Switch
          aria-label="Include the transcript"
          checked={saved.include_transcript}
          onCheckedChange={(enabled) =>
            void save({ ...saved, include_transcript: enabled }, enabled ? 'Transcript included' : 'Transcript left out')
          }
          disabled={saving}
        />
      </div>

      <div className="p-4 border rounded-lg bg-yellow-50">
        <div className="text-sm text-yellow-800">
          Meetings sent to a webhook leave this computer and go to the service behind that URL. Anyone who has the
          URL can usually post to it, so treat it like a password.
        </div>
      </div>
    </div>
  );
}
