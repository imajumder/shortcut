import { Share2 } from "lucide-react";
import { Card } from "../components/common/Card";
import { EmptyState } from "../components/common/EmptyState";

/**
 * Placeholder for the social links page. It is intentionally empty: the
 * sidebar entry exists so the page has a real home once links are added.
 */
export function Socials() {
  return (
    <div className="screen">
      <header className="screen__header">
        <div>
          <p className="eyebrow">Connect</p>
          <h1>Link Socials</h1>
          <p className="screen__subtitle">
            Shortcuts and accounts for the platforms you publish to.
          </p>
        </div>
      </header>

      <Card className="empty-card">
        <EmptyState
          icon={<Share2 size={22} />}
          title="Nothing to link yet"
          description="Social accounts and publishing shortcuts will live here in a future update."
        />
      </Card>
    </div>
  );
}
