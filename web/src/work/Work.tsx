// 060 layer 3 (quick-switch): the right side (command, changes, plan). Until it is here, the changes as they were.
import type { ComponentProps } from "preact";
import { Changes } from "../changes/Changes.tsx";

export function Work(props: ComponentProps<typeof Changes>) {
  return <Changes {...props} />;
}
