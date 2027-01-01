import { afterEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError } from './client';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('API validation errors', () => {
  it('preserves the Worker fieldErrors map on ApiError', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue({
        ok: false,
        status: 400,
        json: async () => ({
          error: 'operatorCollector cannot be zero',
          fieldErrors: { operatorCollector: 'operatorCollector cannot be zero' },
        }),
      }),
    );

    await expect(api.post('/admin/operators', { name: 'Operator', operatorCollector: '0x0' }))
      .rejects.toMatchObject({
        message: 'operatorCollector cannot be zero',
        status: 400,
        fieldErrors: { operatorCollector: 'operatorCollector cannot be zero' },
      });
  });

  it('defaults fieldErrors to an empty map for existing ApiError callers', () => {
    expect(new ApiError('refused', 409).fieldErrors).toEqual({});
  });
});
