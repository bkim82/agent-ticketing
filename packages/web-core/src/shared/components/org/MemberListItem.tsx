import { Badge } from '@vibe/ui/components/Badge';
import type { OrganizationMemberWithProfile } from 'shared/types';
import { MemberRole as MemberRoleEnum } from 'shared/types';
import { useTranslation } from 'react-i18next';
import { UserAvatar } from '@/shared/components/tasks/UserAvatar';

interface MemberListItemProps {
  member: OrganizationMemberWithProfile;
  currentUserId: string | null;
}

export function MemberListItem({ member, currentUserId }: MemberListItemProps) {
  const { t } = useTranslation('organization');
  const isSelf = member.user_id === currentUserId;

  const displayName = member.username || member.user_id;
  const fullName = [member.first_name, member.last_name]
    .filter(Boolean)
    .join(' ');

  return (
    <div className="flex items-center justify-between p-3 border rounded-lg">
      <div className="flex items-center gap-3">
        <UserAvatar
          firstName={member.first_name}
          lastName={member.last_name}
          username={member.username}
          imageUrl={member.avatar_url}
          className="h-8 w-8"
        />
        <div>
          <div className="font-medium text-sm">{fullName || displayName}</div>
          {fullName && member.username && (
            <div className="text-xs text-muted-foreground">
              @{member.username}
            </div>
          )}
          {isSelf && (
            <div className="text-xs text-muted-foreground">
              {t('memberList.you')}
            </div>
          )}
        </div>
        <Badge
          variant={
            member.role === MemberRoleEnum.ADMIN ? 'default' : 'secondary'
          }
        >
          {t('roles.' + member.role.toLowerCase())}
        </Badge>
      </div>
    </div>
  );
}
