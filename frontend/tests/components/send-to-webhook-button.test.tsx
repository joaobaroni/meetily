import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestInstance, type ReactTestRenderer } from 'react-test-renderer';
import type { WebhookDelivery, WebhookPreferences } from '../../src/lib/webhook';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalEvent = { ...await import('@tauri-apps/api/event') };
const originalToast = { ...await import('sonner') };
afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/api/event', () => originalEvent);
  mock.module('sonner', () => originalToast);
});

const toast = { error: mock(() => {}), success: mock(() => {}), info: mock(() => {}), warning: mock(() => {}) };
mock.module('sonner', () => ({ toast }));

let stored: WebhookPreferences;
let sendError: string | null = null;
const invoke = mock(async (command: string, _args?: Record<string, unknown>): Promise<unknown> => {
  if (command === 'get_webhook_preferences') return stored;
  if (command === 'send_meeting_to_webhook') {
    if (sendError) throw sendError;
    return 200;
  }
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));

type Handler = (event: { payload: WebhookDelivery }) => void;
let handlers: Handler[] = [];
let stopped = 0;
const listen = mock(async (_event: string, handler: Handler) => {
  handlers.push(handler);
  return () => {
    stopped += 1;
    handlers = handlers.filter((h) => h !== handler);
  };
});
mock.module('@tauri-apps/api/event', () => ({ ...originalEvent, listen }));
const { SendToWebhookButton } = await import('../../src/components/MeetingDetails/SendToWebhookButton');

let renderer: ReactTestRenderer | undefined;
async function settle() {
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
}
async function mount(props: { canSend?: boolean; hasUnsavedChanges?: boolean } = {}) {
  await act(async () => {
    renderer = create(
      <SendToWebhookButton meetingId="meeting-1" canSend={props.canSend ?? true} hasUnsavedChanges={props.hasUnsavedChanges ?? false} />,
    );
  });
  await settle();
}
const buttons = () => renderer!.root.findAll((n) => n.type === 'button');
async function press(node: ReactTestInstance) {
  await act(async () => { await node.props.onClick(); });
  await settle();
}
async function deliver(delivery: WebhookDelivery) {
  await act(async () => { handlers.forEach((handler) => handler({ payload: delivery })); });
}
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command);

beforeEach(() => {
  stored = { url: 'https://hooks.example.com/catch/1', send_on_summary: true, include_transcript: true };
  sendError = null;
  handlers = [];
  stopped = 0;
  invoke.mockClear();
  listen.mockClear();
  toast.success.mockClear();
  toast.error.mockClear();
});
afterEach(async () => {
  if (renderer) await act(async () => renderer!.unmount());
  renderer = undefined;
});

describe('Send to webhook button', () => {
  test('is absent, and listens for nothing, until a webhook URL is saved', async () => {
    stored = { ...stored, url: '' };
    await mount();
    expect(buttons()).toHaveLength(0);
    expect(listen).not.toHaveBeenCalled();
  });

  test('sends this meeting and confirms', async () => {
    await mount();
    expect(buttons()).toHaveLength(1);
    await press(buttons()[0]);

    expect(calls('send_meeting_to_webhook')[0][1]).toEqual({ meetingId: 'meeting-1' });
    expect(toast.success).toHaveBeenCalledWith('Meeting sent to webhook');
  });

  test('says when unsaved edits were not part of what was sent', async () => {
    await mount({ hasUnsavedChanges: true });
    await press(buttons()[0]);
    expect(toast.success).toHaveBeenCalledWith('Sent the last saved version to webhook');
  });

  test('shows why a send failed', async () => {
    sendError = 'The webhook answered with HTTP 500';
    await mount();
    await press(buttons()[0]);

    expect(toast.error).toHaveBeenCalledWith('The webhook answered with HTTP 500');
    expect(toast.success).not.toHaveBeenCalled();
    // The button is usable again.
    expect(buttons()[0].props.disabled).toBe(false);
  });

  test('reports automatic deliveries for this meeting even while the button is hidden', async () => {
    await mount({ canSend: false });
    expect(buttons()).toHaveLength(0);
    expect(listen.mock.calls[0][0]).toBe('webhook-delivery');

    await deliver({ meeting_id: 'meeting-1', automatic: true, ok: true, error: null });
    expect(toast.success).toHaveBeenCalledWith('Meeting sent to webhook');

    await deliver({ meeting_id: 'meeting-1', automatic: true, ok: false, error: 'Could not connect to the webhook URL' });
    expect(toast.error).toHaveBeenCalledWith('Webhook: Could not connect to the webhook URL');
  });

  test('ignores deliveries of other meetings and its own manual sends', async () => {
    await mount();
    await deliver({ meeting_id: 'meeting-2', automatic: true, ok: true, error: null });
    await deliver({ meeting_id: 'meeting-1', automatic: false, ok: true, error: null });
    await deliver({ meeting_id: 'meeting-1', automatic: false, ok: false, error: 'boom' });

    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).not.toHaveBeenCalled();
  });

  test('stops listening when the meeting is closed', async () => {
    await mount();
    expect(handlers).toHaveLength(1);
    await act(async () => renderer!.unmount());
    renderer = undefined;

    expect(stopped).toBe(1);
    expect(handlers).toHaveLength(0);
  });
});
