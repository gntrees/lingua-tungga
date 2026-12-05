import { Title } from "@solidjs/meta";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/solid/tabs";

const sourceSample = `package money {
  export struct Price {
    amount: Int
    currency: Str
  }

  export fn format(p: Price) -> Str {
    \`\${p.amount / 100}.\${p.amount % 100} \${p.currency}\`
  }
}`;

const tsSample = `import { Price, formatPrice } from "./money";

formatPrice(new Price({ amount: 1250n, currency: "IDR" }));
// 12.50 IDR`;

const pySample = `from gen.money import Price, format_price

format_price(Price(amount=1250, currency="IDR"))
# 12.50 IDR`;

const goSample = `money.FormatPrice(money.Price{Amount: 1250, Currency: "IDR"})
// 12.50 IDR`;

export default function Home() {
  return (
    <div class="landing">
      <Title>Lingua Tungga — one source, three targets</Title>

      <section class="hero">
        <div class="hero-copy">
          <p class="eyebrow">Pure libraries · TypeScript · Python · Go</p>
          <h1>
            One source.
            <br />
            Three targets.
            <br />
            <span>No drift.</span>
          </h1>
          <p class="lede">
            Lingua Tungga is a small language for the logic that must agree everywhere:
            money, validation, data models, and algorithms. Write it once. Import the
            result as ordinary TypeScript, Python, and Go.
          </p>
          <div class="hero-actions">
            <a class="button primary" href="/getting-started">
              Start building
            </a>
            <a class="button ghost" href="/playground">
              Open the playground
            </a>
          </div>
          <div class="hero-meta">
            <span>MIT</span>
            <span>No runtime</span>
            <span>100% conformance</span>
            <span>v{__LT_VERSION__}</span>
          </div>
        </div>

        <div class="hero-code">
          <div class="window-bar">
            <span class="window-dot" />
            <span class="window-dot" />
            <span class="window-dot" />
            <span class="window-name">money.lt</span>
          </div>
          <pre class="source"><code>{sourceSample}</code></pre>
          <div class="hero-tabs">
            <Tabs defaultValue="ts">
              <TabsList aria-label="Generated target">
                <TabsTab value="ts">TypeScript</TabsTab>
                <TabsTab value="py">Python</TabsTab>
                <TabsTab value="go">Go</TabsTab>
              </TabsList>
              <TabsPanel value="ts">
                <pre class="generated"><code>{tsSample}</code></pre>
              </TabsPanel>
              <TabsPanel value="py">
                <pre class="generated"><code>{pySample}</code></pre>
              </TabsPanel>
              <TabsPanel value="go">
                <pre class="generated"><code>{goSample}</code></pre>
              </TabsPanel>
            </Tabs>
          </div>
        </div>
      </section>

      <section class="feature-grid" aria-label="Why Lingua Tungga">
        <article class="feature">
          <p class="feature-index">01</p>
          <h2>Pure by design</h2>
          <p>
            No <code>main</code>, no IO, no exceptions as flow, no shared mutable state.
            The host language keeps the effects; the library keeps the rules.
          </p>
        </article>
        <article class="feature">
          <p class="feature-index">02</p>
          <h2>Identical behavior</h2>
          <p>
            Integer division truncates toward zero. Map iteration is sorted. Display,
            equality, and JSON follow one specification on every target.
          </p>
        </article>
        <article class="feature">
          <p class="feature-index">03</p>
          <h2>Ordinary output</h2>
          <p>
            TypeScript modules, Python packages, and Go packages. No runtime to install,
            no interop layer, no generated code to edit by hand.
          </p>
        </article>
        <article class="feature">
          <p class="feature-index">04</p>
          <h2>Tested across targets</h2>
          <p>
            The same <code>.lt</code> tests run against all three targets. The browser
            playground uses the same compiler, compiled to WebAssembly.
          </p>
        </article>
      </section>

      <section class="language-strip">
        <div>
          <p class="eyebrow">The model</p>
          <h2>Packages in. Libraries out.</h2>
        </div>
        <div class="pipeline" aria-label="Compilation pipeline">
          <div class="pipeline-node">
            <span class="node-label">source</span>
            <code>src/money.lt</code>
          </div>
          <span class="pipeline-arrow" aria-hidden="true">→</span>
          <div class="pipeline-node accent">
            <span class="node-label">compiler</span>
            <code>lt build</code>
          </div>
          <span class="pipeline-arrow" aria-hidden="true">→</span>
          <div class="pipeline-node">
            <span class="node-label">host libraries</span>
            <code>out/ts · out/py · out/go</code>
          </div>
        </div>
      </section>

      <section class="cta">
        <div>
          <p class="eyebrow">From zero to three targets</p>
          <h2>Start with one package.</h2>
          <p>
            Install the compiler, run <code>lt init</code>, and import the result. The
            tutorial builds a catalog and runs its tests on every target.
          </p>
        </div>
        <div class="cta-actions">
          <a class="button primary" href="/install">
            Install
          </a>
          <a class="button ghost" href="/tutorial">
            Read the tutorial
          </a>
        </div>
      </section>
    </div>
  );
}
