import { buttonVariants } from "~/components/ui/button";
import { Kbd } from "~/components/ui/kbd";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "~/components/ui/empty";

export default function NotFound() {
  return (
    <div class="mx-auto flex w-full max-w-5xl flex-1 items-center px-4 py-16 sm:px-6 lg:px-8">
      <Empty class="border">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
              <circle cx="11" cy="11" r="8" />
              <path d="m21 21-4.3-4.3" />
              <path d="M8 11h6" />
            </svg>
          </EmptyMedia>
          <EmptyTitle class="text-lg">That page is not in the book.</EmptyTitle>
          <EmptyDescription>
            Try the <a href="/docs">introduction</a>, the <a href="/docs/guide">language guide</a>, or
            search with <Kbd>⌘K</Kbd>.
          </EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <div class="flex flex-wrap items-center justify-center gap-2">
            <a class={buttonVariants({ variant: "outline" })} href="/docs">
              Back to the docs
            </a>
            <a class={buttonVariants({ variant: "ghost" })} href="/">
              Go to the home page
            </a>
          </div>
        </EmptyContent>
      </Empty>
    </div>
  );
}
