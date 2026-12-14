import { useState } from "react";
import { useT } from "@/i18n/i18n";
import { Button, Dialog, Input } from "@/kit";
import { RECIPE_STEPS, type Recipe, type RecipeStep } from "./model";

/**
 * «Recipe…» (DeveloperWindow.swift `presentRecipe`): the recipe the host worked out from the copy's files,
 * and its build, test and run commands to change; an empty field removes that step.
 */
export function RecipeDialog({ name, recipe, onSave, onClose }: { name: string; recipe: Recipe; onSave: (commands: Recipe["commands"]) => void; onClose: () => void }) {
  const t = useT();
  const [commands, setCommands] = useState(recipe.commands);
  const label = (step: RecipeStep) => (step === "build" ? "Build" : step === "test" ? "Test" : t("Run"));
  return (
    <Dialog
      tall
      width={600}
      title={t("Recipe for {name}", { name })}
      description={t("Commands Earendel uses to build and check this copy, worked out from its files. Change them if other commands are needed; leave a field empty to remove it.")}
      onClose={onClose}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            {t("Close")}
          </Button>
          <Button variant="primary" onClick={() => onSave(commands)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <pre className="max-h-56 overflow-auto rounded-card border border-line bg-panel p-3 font-mono text-small whitespace-pre-wrap">{recipe.text}</pre>
      <div className="mt-4 grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-2">
        {RECIPE_STEPS.map((step) => (
          <label key={step} className="contents">
            <span className="text-small text-muted">{label(step)}</span>
            <Input
              aria-label={t("Command {step}", { step: label(step) })}
              className="font-mono"
              placeholder={t("no command")}
              spellCheck={false}
              value={commands[step]}
              onChange={(e) => setCommands({ ...commands, [step]: e.target.value })}
            />
          </label>
        ))}
      </div>
    </Dialog>
  );
}
