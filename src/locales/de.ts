import data from "./fusion-i18n/de.json";

/**
 * Deutsch Kern-Wörterbuch.
 *
 * Enthält nur echte Übersetzungen der Kernschlüssel; nicht abgedeckte Erweiterungsschlüssel
 * werden zur Laufzeit über die Fallback-Kette „aktive Sprache → en → zh“ aufgelöst.
 */
export const de: Record<string, string> = data;
