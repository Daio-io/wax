import { Badge as RootBadge, Button as RootButton, Panel as RootPanel } from "@acme/ui";
import { Badge as SubpathBadge } from "@acme/ui/badge";
import { Button as SubpathButton } from "@acme/ui/button";
import { Panel } from "@acme/ui/panel";
import { Badge as SiblingBadge } from "@acme/ui/button";
import { Badge as OtherBadge } from "@other/ui/badge";

export function App() {
  return <>
    <RootBadge label="root" />
    <SubpathBadge label="subpath" />
    <RootButton label="root" />
    <SubpathButton label="subpath" />
    <Panel title="exact" />
    <RootPanel title="ambiguous" />
    <SiblingBadge label="wrong subpath" />
    <OtherBadge label="wrong package" />
  </>;
}
