import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useAppRuntime } from '@/shared/hooks/useAppRuntime';
import {
  createMachineClient,
  type MachineClient,
  type MachineTarget,
} from '@/shared/lib/machineClient';

export type SettingsHostTargetId = 'local' | string;

export type SettingsHostTarget = MachineTarget & {
  description?: string;
  status?: 'online' | 'offline';
};

interface SettingsHostContextValue {
  availableHosts: SettingsHostTarget[];
  hostsResolved: boolean;
  selectedHostId: SettingsHostTargetId | null;
  selectedHost: SettingsHostTarget | null;
  setSelectedHostId: (hostId: SettingsHostTargetId) => void;
}

const SettingsHostContext = createContext<SettingsHostContextValue | null>(
  null
);

export function SettingsHostProvider({
  initialHostId,
  children,
}: {
  initialHostId?: SettingsHostTargetId;
  children: ReactNode;
}) {
  const { t } = useTranslation('settings');
  const runtime = useAppRuntime();

  // Machine settings can only be edited on the machine itself.
  const availableHosts = useMemo<SettingsHostTarget[]>(() => {
    if (runtime !== 'local') {
      return [];
    }
    return [
      {
        id: 'local',
        apiHostId: null,
        label: t('settings.hostPicker.thisMachine', 'This machine'),
        description: t('settings.hostPicker.localHost', 'Local host'),
        kind: 'local',
      },
    ];
  }, [runtime, t]);

  const [selectedHostId, setSelectedHostId] =
    useState<SettingsHostTargetId | null>(null);

  useEffect(() => {
    setSelectedHostId((current) => {
      if (current && availableHosts.some((host) => host.id === current)) {
        return current;
      }
      if (
        initialHostId &&
        availableHosts.some((host) => host.id === initialHostId)
      ) {
        return initialHostId;
      }
      return availableHosts[0]?.id ?? null;
    });
  }, [availableHosts, initialHostId]);

  const selectedHost = useMemo(
    () => availableHosts.find((host) => host.id === selectedHostId) ?? null,
    [availableHosts, selectedHostId]
  );

  const value = useMemo<SettingsHostContextValue>(
    () => ({
      availableHosts,
      hostsResolved: true,
      selectedHostId,
      selectedHost,
      setSelectedHostId,
    }),
    [availableHosts, selectedHost, selectedHostId]
  );

  return (
    <SettingsHostContext.Provider value={value}>
      {children}
    </SettingsHostContext.Provider>
  );
}

export function useSettingsHost() {
  const context = useContext(SettingsHostContext);
  if (!context) {
    throw new Error(
      'useSettingsHost must be used within a SettingsHostProvider'
    );
  }
  return context;
}

export function useSettingsMachineClient(): MachineClient | null {
  const runtime = useAppRuntime();
  const { selectedHost } = useSettingsHost();

  return useMemo(() => {
    if (!selectedHost) {
      return null;
    }

    return createMachineClient(runtime, selectedHost);
  }, [runtime, selectedHost]);
}
