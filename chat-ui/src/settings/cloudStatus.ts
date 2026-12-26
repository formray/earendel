import { msg, translate, type Lang } from "@/i18n/i18n";
import { dollars, loopbackAddress, type CloudChoice, type CloudState } from "./cloud";

// The status bar's cloud chip (CloudModels.swift `cloudChipText`, `cloudChipHelp`): the chat's selected
// local or cloud model, today's budget, and «Data leaving the Mac» while a model request
// is out. The gate's state comes with the host's status (`status.cloud`); the chat's model is the one the
// composer chose (v1 `Conversation.model`), a cloud one when its id starts with `cloud/`, as the host decides.

const CLOUD = "cloud/";
const PLAN = "cloud/chatgpt/";

/** The chat's cloud model, labelled as the engine lists it; undefined for a model of this Mac. */
export function chosenCloud(s: CloudState | null, model: string | null | undefined): CloudChoice | undefined {
  if (!model?.startsWith(CLOUD)) return undefined;
  return s?.models.find((m) => m.name === model) ?? { name: model, label: model, provider: "", plan: model.startsWith(PLAN) };
}

/** «Today 0.12 $ of 2.00 $». */
const today = (s: CloudState, lang: Lang) => translate(lang, msg("Today {spent} of {budget}"), { spent: dollars(s.spent, lang), budget: dollars(s.budget, lang) });

function localEndpoint(s: CloudState, choice?: CloudChoice): boolean {
  return (!choice || choice.name.startsWith("cloud/custom/")) &&
    s.providers.some((p) => p.id === "custom" && loopbackAddress(p.baseUrl));
}

/** The chip's words; null hides it (no gate, or the gate off and nothing leaving the Mac). */
export function chipText(s: CloudState | null, chosen: CloudChoice | undefined, lang: Lang): string | null {
  if (!s) return null;
  // Active requests are counted across all chats. The selected model alone cannot identify their destination.
  if (s.active > 0) return localEndpoint(s) ? translate(lang, msg("Data may leave the Mac")) : translate(lang, msg("Data leaving the Mac"));
  if (!s.enabled || s.models.length === 0) return null;
  if (!chosen) return translate(lang, msg("On the Mac"));
  if (localEndpoint(s, chosen)) return translate(lang, msg("Local endpoint · {model}"), { model: chosen.label });
  // The plan has its own limit, not the dollar budget (OpenAI's guidelines: "Using ChatGPT plan").
  return chosen.plan
    ? translate(lang, msg("ChatGPT: {model} · Uses your plan"), { model: chosen.label })
    : translate(lang, msg("Cloud: {model} · {budget}"), { model: chosen.label, budget: today(s, lang) });
}

/** What the choice means for the person's data: the chip's hover and spoken label. */
export function chipHelp(s: CloudState | null, chosen: CloudChoice | undefined, lang: Lang): string {
  if (!s) return "";
  if (s.active > 0) return localEndpoint(s)
    ? translate(lang, msg("A request is in progress. A local endpoint may forward messages."))
    : translate(lang, msg("A request is on its way to the chosen cloud provider."));
  if (chosen && localEndpoint(s, chosen))
    return translate(lang, msg("This chat uses {model} through an endpoint on this Mac. The endpoint may forward messages. For a new empty project, Send also authorizes the files the model will produce for that job."), { model: chosen.label });
  if (chosen?.plan)
    return translate(
      lang,
      msg("This chat uses {model} with your ChatGPT plan: messages leave the Mac for OpenAI. It counts toward the plan’s limit, which you can see and change in ChatGPT › Settings › Usage. For a new empty project, Send also authorizes the files the model will produce for that job."),
      { model: chosen.label },
    );
  if (chosen)
    return translate(lang, msg("This chat uses {model}: messages leave the Mac for {provider}. For a new empty project, Send also authorizes the files the model will produce for that job."), {
      model: chosen.label,
      provider: chosen.provider || translate(lang, msg("the provider")),
    });
  return translate(lang, msg("Arc uses a local model. If you approve a cloud delegation, the task and project files may leave your Mac."));
}

/** One line of the chip's menu: a model to choose (`name`, null for the Mac) or a heading (`header`). */
export type CloudMenuItem = { title: string; name: string | null; header: boolean };

/** The chip's menu (CloudModels.swift `cloudMenuItems`): the Mac first, then where each cloud model sends messages. */
export function cloudMenu(s: CloudState, lang: Lang): CloudMenuItem[] {
  const items: CloudMenuItem[] = [{ title: translate(lang, msg("On the Mac (Arc’s local model)")), name: null, header: false }];
  if (s.models.length === 0) return items;
  items.push({ title: translate(lang, msg("New empty project: Send authorizes the request and the files the model will produce for this job only.")), name: null, header: true });
  for (const m of s.models.filter((m) => !m.plan))
    items.push({
      title: localEndpoint(s, m)
        ? translate(lang, msg("{model} · Local endpoint (may forward messages)"), { model: m.label })
        : translate(lang, msg("{model} · {provider} (cloud, leaves the Mac)"), { model: m.label, provider: m.provider }),
      name: m.name,
      header: false,
    });
  const plan = s.models.filter((m) => m.plan);
  if (plan.length > 0) items.push({ title: translate(lang, msg("In the cloud · ChatGPT")), name: null, header: true });
  for (const m of plan) items.push({ title: translate(lang, msg("{model} (with your plan, leaves the Mac)"), { model: m.label }), name: m.name, header: false });
  return items;
}
