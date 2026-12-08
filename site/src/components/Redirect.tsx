import { onSettled } from "solid-js";

export default function Redirect(props: { to: string }) {
  onSettled(() => {
    window.location.replace(props.to);
  });
  return null;
}
