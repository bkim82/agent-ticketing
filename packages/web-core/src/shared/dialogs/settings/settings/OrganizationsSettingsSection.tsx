import { useTranslation } from 'react-i18next';
import { SpinnerIcon, SignInIcon } from '@phosphor-icons/react';
import { useUserOrganizations } from '@/shared/hooks/useUserOrganizations';
import { useOrganizationSelection } from '@/shared/hooks/useOrganizationSelection';
import { useOrganizationMembers } from '@/shared/hooks/useOrganizationMembers';
import { useAuth } from '@/shared/hooks/auth/useAuth';
import { OAuthDialog } from '@/shared/dialogs/global/OAuthDialog';
import { MemberListItem } from '@/shared/components/org/MemberListItem';
import { PrimaryButton } from '@vibe/ui/components/PrimaryButton';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  DropdownMenuTriggerButton,
} from '@vibe/ui/components/Dropdown';
import { SettingsCard, SettingsField } from './shared/SettingsComponents';

export function OrganizationsSettingsSection() {
  const { t } = useTranslation('organization');
  const { isSignedIn, isLoaded, userId } = useAuth();

  // This fork has one shared organization that every allowed user joins
  // automatically. Members are managed with ALLOWED_EMAILS on the server.
  const {
    data: orgsResponse,
    isLoading: orgsLoading,
    error: orgsError,
  } = useUserOrganizations();

  const { selectedOrgId, selectedOrg, handleOrgSelect } =
    useOrganizationSelection({ organizations: orgsResponse });

  const { data: members = [], isLoading: loadingMembers } =
    useOrganizationMembers(selectedOrgId);

  if (!isLoaded || orgsLoading) {
    return (
      <div className="flex items-center justify-center py-8 gap-2">
        <SpinnerIcon
          className="size-icon-lg animate-spin text-brand"
          weight="bold"
        />
        <span className="text-normal">
          {t('settings.loadingOrganizations')}
        </span>
      </div>
    );
  }

  if (!isSignedIn) {
    return (
      <div className="space-y-4">
        <div>
          <h3 className="text-base font-medium text-high">
            {t('loginRequired.title')}
          </h3>
          <p className="text-sm text-low mt-1">
            {t('loginRequired.description')}
          </p>
        </div>
        <PrimaryButton
          variant="secondary"
          value={t('loginRequired.action')}
          onClick={() => void OAuthDialog.show({})}
        >
          <SignInIcon className="size-icon-xs mr-1" weight="bold" />
        </PrimaryButton>
      </div>
    );
  }

  if (orgsError) {
    return (
      <div className="py-8">
        <div className="bg-error/10 border border-error/50 rounded-sm p-4 text-error">
          {orgsError instanceof Error
            ? orgsError.message
            : t('settings.loadError')}
        </div>
      </div>
    );
  }

  const organizations = orgsResponse?.organizations ?? [];

  return (
    <>
      {/* Only shown if this account somehow belongs to more than one. */}
      {organizations.length > 1 && (
        <SettingsCard
          title={t('settings.title')}
          description={t('settings.description')}
        >
          <SettingsField
            label={t('settings.selectLabel')}
            description={t('settings.selectHelper')}
          >
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <DropdownMenuTriggerButton
                  label={selectedOrg?.name || t('settings.selectPlaceholder')}
                  className="w-full justify-between"
                />
              </DropdownMenuTrigger>
              <DropdownMenuContent className="w-[var(--radix-dropdown-menu-trigger-width)]">
                {organizations.map((org) => (
                  <DropdownMenuItem
                    key={org.id}
                    onClick={() => handleOrgSelect(org.id)}
                  >
                    {org.name}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          </SettingsField>
        </SettingsCard>
      )}

      {selectedOrg && (
        <SettingsCard
          title={t('memberList.title')}
          description={t('memberList.description', {
            orgName: selectedOrg.name,
          })}
        >
          {loadingMembers ? (
            <div className="flex items-center justify-center py-4 gap-2">
              <SpinnerIcon className="size-icon-sm animate-spin" />
              <span className="text-sm text-low">
                {t('memberList.loading')}
              </span>
            </div>
          ) : members.length === 0 ? (
            <div className="text-center py-4 text-sm text-low">
              {t('memberList.none')}
            </div>
          ) : (
            <div className="space-y-2">
              {members.map((member) => (
                <MemberListItem
                  key={member.user_id}
                  member={member}
                  currentUserId={userId}
                />
              ))}
            </div>
          )}
        </SettingsCard>
      )}
    </>
  );
}

// Alias for backwards compatibility
export { OrganizationsSettingsSection as OrganizationsSettingsSectionContent };
