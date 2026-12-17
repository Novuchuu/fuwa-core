import { afterEach, expect, it, vi } from 'vitest';
import { requireLocalNetwork } from '../src/localNetwork';

afterEach(() => {
  delete window.FuwaLocalNetwork;
  vi.useRealTimers();
});

it('does not prompt on older devices or when access is already granted', async () => {
  await requireLocalNetwork();
  const request = vi.fn();
  window.FuwaLocalNetwork = { granted: () => true, request };
  await requireLocalNetwork();
  expect(request).not.toHaveBeenCalled();
});

it('waits for one permission result and checks the actual grant before pairing', async () => {
  let granted = false;
  const request = vi.fn();
  window.FuwaLocalNetwork = { granted: () => granted, request };
  const pending = Promise.all([requireLocalNetwork(), requireLocalNetwork()]);
  expect(request).toHaveBeenCalledTimes(1);
  window.dispatchEvent(new Event('fuwa-local-network-result'));
  await expect(pending).rejects.toThrow('Android Settings');
  const retry = requireLocalNetwork();
  expect(request).toHaveBeenCalledTimes(2);
  granted = true;
  window.dispatchEvent(new Event('fuwa-local-network-result'));
  await retry;
});

it('lets the user retry if Android never returns a permission result', async () => {
  vi.useFakeTimers();
  window.FuwaLocalNetwork = { granted: () => false, request: vi.fn() };
  const attempt = expect(requireLocalNetwork()).rejects.toThrow('local network access');
  vi.advanceTimersByTime(120_000);
  await attempt;
});
