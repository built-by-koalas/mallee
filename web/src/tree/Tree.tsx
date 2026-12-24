// 060 layer 1 (web-cards): the narrow tree at the left. Until it is here, the list as it was.
import type { ComponentProps } from "preact";
import { Sidebar } from "../Sidebar.tsx";

export function Tree(props: ComponentProps<typeof Sidebar>) {
  return <Sidebar {...props} />;
}
