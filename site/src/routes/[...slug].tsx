import { Show } from "solid-js";
import { useLocation } from "@solidjs/router";
import { docs } from "../content.generated";
import NotFound from "../components/NotFound";
import Redirect from "../components/Redirect";

export default function CatchAll() {
  const location = useLocation();
  const path = () => {
    const clean = location.pathname.replace(/\.html$/, "").replace(/\/+$/, "");
    return clean || "/";
  };
  const target = () => {
    const legacy = `/docs${path()}`;
    if (legacy === path()) return null;
    return docs.some((entry) => entry.href === legacy) ? legacy : null;
  };

  return (
    <Show when={target()} fallback={<NotFound />}>
      {(to) => <Redirect to={to()} />}
    </Show>
  );
}
