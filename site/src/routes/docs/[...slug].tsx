import { useParams } from "@solidjs/router";
import DocsArticle from "../../components/DocsArticle";

export default function DocPage() {
  const params = useParams();
  return <DocsArticle slug={String(params.slug ?? "")} />;
}
