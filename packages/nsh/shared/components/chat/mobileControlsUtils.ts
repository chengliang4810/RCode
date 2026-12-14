import type { Agent } from '../../lib/session/projection';
import { getProviderModelDisplayName, type DisplayProvider } from '../../lib/modelDisplay';

export type MobileControlsPanel = 'model' | 'agent' | 'variant' | null;
export type ControlledModelSelection = { providerID: string; modelID: string; agent: string | null };

export const resolveAgentModelSelection = (
    selection: ControlledModelSelection,
    agentName: string,
    agents: Array<{ name: string; model?: { providerID?: string; modelID?: string } }>,
    providers: Array<{ id: string; models?: Array<{ id: string }> }>,
): ControlledModelSelection => {
    const selectedAgent = agents.find((agent) => agent.name === agentName);
    const pinnedProviderID = selectedAgent?.model?.providerID;
    const pinnedModelID = selectedAgent?.model?.modelID;
    const pinnedModelExists = Boolean(pinnedProviderID && pinnedModelID && providers.some((provider) => (
        provider.id === pinnedProviderID && provider.models?.some((model) => model.id === pinnedModelID)
    )));
    return {
        providerID: pinnedModelExists ? pinnedProviderID! : selection.providerID,
        modelID: pinnedModelExists ? pinnedModelID! : selection.modelID,
        agent: agentName,
    };
};

export const isPrimaryMode = (mode?: string) => mode === 'primary' || mode === 'all' || mode === undefined || mode === null;

type PrimaryAgent = Pick<Agent, 'name'> & Partial<Pick<Agent, 'mode'>>;
const getCyclablePrimaryAgents = (agents: PrimaryAgent[]) => agents.filter((agent) => isPrimaryMode(agent.mode));

export const getCycledPrimaryAgentName = (
    agents: PrimaryAgent[],
    currentAgentName: string | undefined,
    direction: 1 | -1 = 1,
) => {
    const primaryAgents = getCyclablePrimaryAgents(agents);
    if (!primaryAgents.length) {
        return null;
    }

    const currentIndex = primaryAgents.findIndex((agent) => agent.name === currentAgentName);
    if (currentIndex < 0) return primaryAgents[direction > 0 ? 0 : primaryAgents.length - 1]?.name ?? null;
    if (primaryAgents.length === 1) return null;
    const nextIndex = (currentIndex + direction + primaryAgents.length) % primaryAgents.length;
    return primaryAgents[nextIndex]?.name ?? null;
};

const capitalizeLabel = (value: string) => value.charAt(0).toUpperCase() + value.slice(1);

export const getAgentDisplayName = (agents: PrimaryAgent[], agentName?: string) => {
    if (agentName) {
        const agent = agents.find((entry) => entry.name === agentName);
        return agent ? capitalizeLabel(agent.name) : capitalizeLabel(agentName);
    }

    return '';
};

export const getModelDisplayName = (
    provider: DisplayProvider,
    modelId: string | undefined,
    fallbackLabel = '',
) => {
    return getProviderModelDisplayName(provider, modelId, { fallbackLabel });
};

export const formatEffortLabel = (variant?: string) => {
    if (!variant || variant.trim().length === 0) {
        return 'Default';
    }
    const trimmed = variant.trim();
    if (/^\d+(\.\d+)?$/.test(trimmed)) {
        return trimmed;
    }
    return capitalizeLabel(trimmed);
};
