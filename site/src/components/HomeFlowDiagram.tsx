import { Show, createSignal, onCleanup } from "solid-js";
import {
  Background,
  Handle,
  Position,
  SolidFlow,
  type NodeProps,
  type NodeTypes,
} from "@dschz/solid-flow";
import "@dschz/solid-flow/base.css";
import { FLOW_TARGETS, SourceCard, CompilerCard, TargetCard, OutputsCard } from "./home-flow-parts";

type FlowData = { vertical: boolean };
type TargetData = FlowData & { target: (typeof FLOW_TARGETS)[number] };

function SourceNode(props: NodeProps<FlowData, "source">) {
  return (
    <div class={props.data.vertical ? "w-[300px]" : "w-[280px]"}>
      <SourceCard class="w-full" />
      <Handle
        type="source"
        position={props.data.vertical ? Position.Bottom : Position.Right}
        class="home-flow-handle"
      />
    </div>
  );
}

function CompilerNode(props: NodeProps<FlowData, "compiler">) {
  return (
    <div class={props.data.vertical ? "w-[176px]" : "w-[176px]"}>
      <CompilerCard class="w-full" />
      <Handle
        type="target"
        position={props.data.vertical ? Position.Top : Position.Left}
        class="home-flow-handle"
      />
      <Handle
        type="source"
        position={props.data.vertical ? Position.Bottom : Position.Right}
        class="home-flow-handle"
      />
    </div>
  );
}

function TargetNode(props: NodeProps<TargetData, "target">) {
  return (
    <div class="w-[220px]">
      <TargetCard target={props.data.target} class="w-full" />
      <Handle type="target" position={Position.Left} class="home-flow-handle" />
    </div>
  );
}

function OutputsNode() {
  return (
    <div class="w-[300px]">
      <OutputsCard class="w-full" />
      <Handle type="target" position={Position.Top} class="home-flow-handle" />
    </div>
  );
}

const nodeTypes = {
  source: SourceNode,
  compiler: CompilerNode,
  target: TargetNode,
  outputs: OutputsNode,
} satisfies NodeTypes;

const DESKTOP_NODES = [
  { id: "source", type: "source", position: { x: 0, y: 69 }, data: { vertical: false } },
  { id: "compiler", type: "compiler", position: { x: 380, y: 132 }, data: { vertical: false } },
  ...FLOW_TARGETS.map((target, index) => ({
    id: target.id,
    type: "target",
    position: { x: 680, y: 8 + index * 64 },
    data: { vertical: false, target },
  })),
];

const DESKTOP_EDGES = [
  { id: "source-compiler", source: "source", target: "compiler", animated: true },
  ...FLOW_TARGETS.map((target) => ({
    id: `compiler-${target.id}`,
    source: "compiler",
    target: target.id,
    animated: true,
  })),
];

const MOBILE_NODES = [
  { id: "source", type: "source", position: { x: 0, y: 0 }, data: { vertical: true } },
  { id: "compiler", type: "compiler", position: { x: 62, y: 221 }, data: { vertical: true } },
  { id: "outputs", type: "outputs", position: { x: 0, y: 317 }, data: { vertical: true } },
];

const MOBILE_EDGES = [
  { id: "source-compiler", source: "source", target: "compiler", animated: true },
  { id: "compiler-outputs", source: "compiler", target: "outputs", animated: true },
];

function FlowCanvas(props: { layout: "desktop" | "mobile" }) {
  const desktop = () => props.layout === "desktop";
  return (
    <SolidFlow
      class="home-flow"
      defaultNodes={desktop() ? DESKTOP_NODES : MOBILE_NODES}
      defaultEdges={desktop() ? DESKTOP_EDGES : MOBILE_EDGES}
      nodeTypes={nodeTypes}
      fitView
      fitViewOptions={{ padding: 0.06, maxZoom: 1 }}
      minZoom={0.5}
      maxZoom={1}
      nodesDraggable={false}
      nodesConnectable={false}
      nodesFocusable={false}
      edgesFocusable={false}
      elementsSelectable={false}
      panOnDrag={false}
      zoomOnScroll={false}
      zoomOnPinch={false}
      zoomOnDoubleClick={false}
      preventScrolling={false}
      proOptions={{ hideAttribution: true }}
    >
      <Background variant="dots" gap={22} size={1.2} />
    </SolidFlow>
  );
}

export default function HomeFlowDiagram() {
  const query = window.matchMedia("(min-width: 900px)");
  const [desktop, setDesktop] = createSignal(query.matches);
  const onChange = (event: MediaQueryListEvent) => setDesktop(event.matches);
  query.addEventListener("change", onChange);
  onCleanup(() => query.removeEventListener("change", onChange));

  return (
    <div class="home-flow-frame" aria-hidden="true">
      <Show when={desktop()} keyed fallback={<FlowCanvas layout="mobile" />}>
        <FlowCanvas layout="desktop" />
      </Show>
    </div>
  );
}
