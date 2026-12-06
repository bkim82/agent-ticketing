import { type ReactNode, useContext } from 'react';
import { createHmrContext } from '@/shared/lib/hmrContext';

/**
 * Whether this app has a shared server to talk to.
 *
 * The local app learns it at runtime from `/api/info` (`shared_api_base`),
 * set with `VK_SHARED_API_BASE`. The remote web app is served by the shared
 * server itself, so it always has one.
 */
export interface CloudAvailability {
  cloud: boolean;
}

export const NO_CLOUD: CloudAvailability = { cloud: false };

function isSet(value: string | null | undefined): boolean {
  return !!value && value.trim() !== '';
}

export function getCloudAvailability(info: {
  shared_api_base?: string | null;
}): CloudAvailability {
  return { cloud: isSet(info.shared_api_base) };
}

const CloudAvailabilityContext = createHmrContext<CloudAvailability>(
  'CloudAvailabilityContext',
  NO_CLOUD
);

export function CloudAvailabilityProvider({
  value,
  children,
}: {
  value: CloudAvailability;
  children: ReactNode;
}) {
  return (
    <CloudAvailabilityContext.Provider value={value}>
      {children}
    </CloudAvailabilityContext.Provider>
  );
}

/** True only when a cloud address is configured. Gate every cloud feature on this. */
export function useCloudAvailable(): boolean {
  return useContext(CloudAvailabilityContext).cloud;
}
