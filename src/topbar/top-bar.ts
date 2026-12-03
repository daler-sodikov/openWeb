// The top bar of the window: product name, the main menu, the project (a
// colored initials badge and its name), the run toolbar and the Search
// Everywhere button. There is no settings button: no settings action exists
// yet, and the design allows one only when it does something real.
import "../styles/topbar.css";

import { MenuBar } from "../menu/menu-bar";
import type { MenuHost } from "../menu/model";
import { uiIcon } from "../ui/icons";
import { iconButton } from "../ui/primitives";
import { create } from "../ui/primitives/dom";
import { BADGE_COLORS, badgeIndex, projectInitials } from "./badge";

/** What the top bar needs from the workbench. */
export interface TopBarHost extends MenuHost {
  /** Opens Search Everywhere. */
  search(): void;
}

export interface TopBarOptions {
  /** The product name, shown as the brand. */
  appName: string;
  host: TopBarHost;
  mac: boolean;
  /** Widgets that belong to the bar and are not mine (the run toolbar). */
  extras?: readonly HTMLElement[];
  /** See `MenuBarOptions.keysBlocked`. */
  keysBlocked?: () => boolean;
}

export class TopBar {
  readonly element = create("header", "topbar", { "data-testid": "top-bar" });
  readonly menuBar: MenuBar;
  private readonly project = create("div", "topbar-project", { "data-testid": "project" });
  private readonly badge = create("span", "topbar-badge", {
    "aria-hidden": "true",
    "data-testid": "project-badge",
  });
  private readonly name = create("span", "topbar-project-name", { "data-testid": "project-name" });

  constructor(options: TopBarOptions) {
    const brand = create("span", "topbar-brand", { "data-testid": "app-name" });
    brand.textContent = options.appName;

    this.menuBar = new MenuBar({
      host: options.host,
      mac: options.mac,
      ...(options.keysBlocked ? { keysBlocked: options.keysBlocked } : {}),
    });

    this.project.hidden = true;
    this.project.append(this.badge, this.name);

    const shortcut = options.host.shortcutFor("searchEverywhere");
    const search = iconButton({
      label: shortcut ? `Search Everywhere (${shortcut})` : "Search Everywhere",
      icon: uiIcon("search"),
      onClick: () => {
        options.host.search();
      },
      testId: "topbar-search",
    });

    const spacer = create("span", "topbar-spacer");
    this.element.append(brand, this.menuBar.element, this.project, spacer);
    if (options.extras?.length) this.element.append(...options.extras);
    this.element.append(search);
  }

  /** Shows the open project (name, initials badge, root as tooltip), or hides it. */
  setProject(name: string | null, root = ""): void {
    this.project.hidden = name === null;
    if (name === null) {
      this.name.textContent = "";
      this.badge.textContent = "";
      return;
    }
    this.name.textContent = name;
    this.project.title = root;
    this.badge.textContent = projectInitials(name);
    this.badge.className = `topbar-badge topbar-badge-${String(badgeIndex(name) % BADGE_COLORS)}`;
  }

  /** Removes the listeners of the menu bar. */
  dispose(): void {
    this.menuBar.dispose();
  }
}
