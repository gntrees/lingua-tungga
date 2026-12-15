import { For, Show, createMemo } from "solid-js";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "~/components/ui/collapsible";
import { cn } from "~/lib/utils";

export type FileTreeItem =
  | { type: "file"; name: string; path: string }
  | { type: "folder"; name: string; path: string; children: FileTreeItem[] };

type FolderNode = Extract<FileTreeItem, { type: "folder" }>;

export function fileTreeItems(paths: string[]): FileTreeItem[] {
  const root: FolderNode = { type: "folder", name: "", path: "", children: [] };
  for (const path of [...paths].sort((a, b) => a.localeCompare(b))) {
    const parts = path.split("/");
    let parent = root;
    for (const [index, part] of parts.entries()) {
      const full = parts.slice(0, index + 1).join("/");
      const existing = parent.children.find((child) => child.path === full);
      if (existing?.type === "folder") {
        parent = existing;
        continue;
      }
      if (index === parts.length - 1) {
        parent.children.push({ type: "file", name: part, path: full });
      } else {
        const folder: FolderNode = { type: "folder", name: part, path: full, children: [] };
        parent.children.push(folder);
        parent = folder;
      }
    }
  }
  const sortItems = (items: FileTreeItem[]) => {
    items.sort((a, b) => {
      if (a.type !== b.type) return a.type === "folder" ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const item of items) {
      if (item.type === "folder") sortItems(item.children);
    }
    return items;
  };
  return sortItems(root.children);
}

function FileTreeFolder(props: {
  node: FolderNode;
  selected: string;
  entry?: string;
  onSelect: (path: string) => void;
}) {
  return (
    <Collapsible defaultOpen class="group/folder">
      <CollapsibleTrigger
        render={(triggerProps) => (
          <Button
            {...triggerProps}
            variant="ghost"
            size="sm"
            class="group/folder-trigger h-7 w-full justify-start gap-1.5 px-2 font-mono text-[0.72rem] font-normal aria-expanded:bg-transparent aria-expanded:hover:bg-muted dark:aria-expanded:hover:bg-muted/50"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
              class="size-3.5 text-muted-foreground transition-transform group-aria-expanded/folder-trigger:rotate-90"
            >
              <path d="m9 18 6-6-6-6" />
            </svg>
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
              class="size-3.5 text-muted-foreground"
            >
              <path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" />
            </svg>
            <span class="truncate">{props.node.name}</span>
          </Button>
        )}
      />
      <CollapsibleContent>
        <div class="ml-3 flex flex-col gap-0.5">
          <For each={props.node.children}>
            {(child) => (
              <FileTreeNode
                node={child}
                selected={props.selected}
                entry={props.entry}
                onSelect={props.onSelect}
              />
            )}
          </For>
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

function FileTreeNode(props: {
  node: FileTreeItem;
  selected: string;
  entry?: string;
  onSelect: (path: string) => void;
}) {
  if (props.node.type === "folder") {
    return (
      <FileTreeFolder
        node={props.node}
        selected={props.selected}
        entry={props.entry}
        onSelect={props.onSelect}
      />
    );
  }
  const active = () => props.selected === props.node.path;
  return (
    <Button
      variant="ghost"
      size="sm"
      class={cn(
        "h-7 w-full justify-start gap-1.5 px-2 font-mono text-[0.72rem] font-normal",
        active() && "bg-accent text-accent-foreground",
      )}
      aria-current={active() ? "true" : undefined}
      title={props.node.path}
      onClick={() => props.onSelect(props.node.path)}
    >
      <span
        class={cn(
          "size-1.5 shrink-0 rounded-[2px]",
          props.node.name.endsWith(".lt") ? "bg-primary" : "bg-muted-foreground/40",
        )}
      />
      <span class="truncate">{props.node.name}</span>
      <Show when={props.entry === props.node.path}>
        <Badge variant="secondary" class="ml-auto h-4 px-1 font-mono text-[9px] lowercase">
          entry
        </Badge>
      </Show>
    </Button>
  );
}

export function FileTree(props: {
  paths: string[];
  selected?: string;
  entry?: string;
  onSelect: (path: string) => void;
  class?: string;
}) {
  const items = createMemo(() => fileTreeItems(props.paths));
  return (
    <div class={cn("flex w-full min-w-0 flex-col gap-0.5 py-1", props.class)}>
      <For each={items()}>
        {(node) => (
          <FileTreeNode
            node={node}
            selected={props.selected ?? ""}
            entry={props.entry}
            onSelect={props.onSelect}
          />
        )}
      </For>
    </div>
  );
}
