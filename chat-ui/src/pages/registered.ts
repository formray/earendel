/**
 * The pages other areas own (6b's Capabilities and Connectors, 6c's Projects), registered before the first render so
 * `#/<name>` opens them on a cold load too. Each owner adds here one import of its own file that calls `registerPage`.
 */
import "@/settings/register";
import "@/workspace/projects/register";
