import { describe, it, expect } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  CloudAvailabilityProvider,
  getCloudAvailability,
  useCloudAvailable,
  type CloudAvailability,
} from './useCloudAvailability';

describe('getCloudAvailability', () => {
  it('has no cloud when /api/info reports no address', () => {
    expect(getCloudAvailability({ shared_api_base: null })).toEqual({
      cloud: false,
    });
    expect(getCloudAvailability({})).toEqual({ cloud: false });
  });

  it('treats an empty or blank address as not configured', () => {
    expect(getCloudAvailability({ shared_api_base: '  ' })).toEqual({
      cloud: false,
    });
  });

  it('has a cloud when the API address is set', () => {
    expect(
      getCloudAvailability({ shared_api_base: 'http://localhost:3000' })
    ).toEqual({ cloud: true });
  });
});

function Probe() {
  return <span>{`cloud=${useCloudAvailable()}`}</span>;
}

function render(value?: CloudAvailability) {
  return renderToStaticMarkup(
    value ? (
      <CloudAvailabilityProvider value={value}>
        <Probe />
      </CloudAvailabilityProvider>
    ) : (
      <Probe />
    )
  );
}

describe('useCloudAvailable', () => {
  it('reports no cloud without a provider', () => {
    expect(render()).toContain('cloud=false');
  });

  it('reads the provided availability', () => {
    expect(render({ cloud: true })).toContain('cloud=true');
    expect(render({ cloud: false })).toContain('cloud=false');
  });
});
