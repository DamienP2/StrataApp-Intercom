// Les erreurs du serveur (texte court en anglais), dites en français.
import { ApiError } from './api';

const FR: Record<string, string> = {
  'you cannot talk': 'Vous ne pouvez pas parler',
  'no such key': 'Touche inconnue',
  'no such panel': 'Panel inconnu',
  'no such partyline': 'Partyline inconnue',
  'a key needs a target': 'Il faut une cible',
  'a key needs an alias': 'Il faut un alias',
  'this target does not go with this type of key': 'Cette cible ne va pas avec ce type',
  'you cannot set up the keys': 'Vous ne pouvez pas régler les touches',
  'this panel is not yours': 'Ce panel n’est pas à vous',
  'a key talks or listens': 'Parler ou écouter',
  'this key does not allow it': 'La touche ne le permet pas',
  'no free key': 'Plus de touche libre',
  'already used': 'Déjà pris',
  'a number is needed': 'Il faut un numéro',
  'an alias is needed': 'Il faut un alias',
  'not found': 'Introuvable',
  'only the server administrators': 'Réservé aux administrateurs',
  'no access to Intercom': 'Pas d’accès à Intercom',
};

export function serverError(m: string): string {
  if (FR[m]) return FR[m];
  if (m.startsWith('given by the group key ')) return `Donné par la touche de groupe ${m.slice(23)}`;
  if (m.startsWith('unknown target')) return 'Cible inconnue';
  return m.charAt(0).toUpperCase() + m.slice(1);
}

export function friendly(e: unknown): string {
  if (e instanceof ApiError && e.status === 0) return 'Le serveur ne répond pas';
  return serverError((e as Error)?.message ?? String(e));
}
