import { onSettled } from "solid-js";

export default function ExamplesRedirect() {
  onSettled(() => {
    window.location.replace("/playground");
  });
  return null;
}
