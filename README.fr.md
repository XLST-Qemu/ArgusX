<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="Logo d’ArgusX">

# ArgusX

**Gestionnaire de tâches Windows natif, rapide, épuré et pensé pour les utilisateurs avancés**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · **Français** · [Русский](README.ru.md)

[![Plateforme](https://img.shields.io/static/v1?label=Plateforme&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Licence](https://img.shields.io/static/v1?label=Licence&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[Fonctionnalités](#features) · [Téléchargement](#download) · [Compilation depuis les sources](#build-from-source) · [Raccourcis clavier](#keyboard-shortcuts) · [Documentation](#documentation)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="Page Processus d’ArgusX avec le thème OLED noir pur, groupes d’applications, aperçu des ressources en haut et détails du processus.">

<br>

**ArgusX** est un gestionnaire de tâches Windows natif axé sur un diagnostic système et un contrôle des processus rapides et épurés, dérivé et enrichi du projet open source [Argus](https://github.com/Ray-lea/Argus) (`AGPL-3.0-or-later`). Écrit en Rust sur les API natives de Windows avec les composants natifs GPUI Kit, il conserve une faible empreinte et un haut taux de rafraîchissement tout en ajoutant la gouvernance de l’ordonnancement, l’analyse de latence DPC/ISR, le diagnostic VRAM, le nettoyage et la garde mémoire, les timings mémoire, la coordination avec XLST-ACE, un inspecteur de processus 4 en 1 et un gestionnaire de démarrage en trois sections.

## ✨ Fonctionnalités

### 🚀 Améliorations exclusives d’ArgusX

> Les fonctions ci-dessous complètent Argus. Toutes les captures utilisent le thème OLED noir pur intégré (interface en anglais).

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="Page Ordonnanceur : coordination XLST-ACE, profils, règles par processus et journal de gouvernance"><br><b>Ordonnanceur et mode jeu</b>: Quatre emplacements de profil et des règles par processus avec priorité, affinité, CPU Sets, mode efficacité, priorité E/S et mémoire, plafonds stricts CPU/mémoire par Job Object, déclencheurs conditionnels différés, isolation des cœurs et masques d’affinité ; ProBalance à trois niveaux, retour arrière sans perte du mode jeu, mode simulation et journal de gouvernance ; détecte XLST-ACE et s’efface ou s’y relie en un clic pour éviter les conflits.</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="Page Latence DPC : ISR, DPC, Timer DPC, Threaded DPC et latence de réveil de l’ordonnanceur en direct"><br><b>Latence DPC / ISR</b>: Précharge le suivi ETW tant que la page est visible et affiche en direct les latences ISR, DPC, Timer DPC, Threaded DPC et de réveil de l’ordonnanceur ; attribue les événements aux pilotes et routines avec seuils d’avertissement/critique, statistiques, historique et accès DPC/Timer Fix, puis arrête la collecte en quittant la page.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="Page VRAM : répartition, courbe de tendance et tendances et pics par processus"><br><b>Diagnostic VRAM</b>: S’adapte aux GPU dédiés et aux budgets partagés des GPU intégrés, avec répartition de la VRAM, tendance dans la page et marqueur de pic, tendance et pic par processus (repliés par défaut), libération sûre de la VRAM, alertes de pression et liaison aux processus suivis.</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="Page Nettoyage mémoire : composition, préréglages, cibles et garde mémoire"><br><b>Nettoyage et garde mémoire</b>: Aperçu de la mémoire physique et du cache récupérable ; préréglages doux, profond, jeu de travail seul et personnalisé ; cibles de nettoyage par élément avec niveaux de risque ; la garde mémoire réduit les jeux de travail en arrière-plan sous pression durable, avec nettoyage automatique par seuil/minuteur, raccourci de libération et cession à XLST-ACE.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="Page Timings mémoire : fréquences, timings, PMIC et modules"><br><b>Timings mémoire</b>: Lit les données DDR5 SPD/PMIC et AMD UMC pour afficher la fréquence mémoire, FCLK/UCLK, timings primaires et secondaires, rafraîchissement et tertiaires, tension/courant/puissance du PMIC, détails DRAM et module, et état de température, avec actualisation et vue brute.</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="Page Processus : bascule entre applications, arbre des processus et liste, et recherche"><br><b>Gestion des processus et inspecteur 4 en 1</b>: Vues applications, arbre des processus et liste ; tri par nom Windows/pinyin, descriptions des sous-processus de navigateur, sélection multiple et actions par lot, confirmation avant fin, Échap pour réduire, jusqu’à 100 processus suivis et treemap des processus ; l’inspecteur 4 en 1 couvre threads, modules DLL, carte mémoire virtuelle et chaînes d’attente (détection d’interblocage/fenêtre figée), ainsi que la réduction du jeu de travail et le blocage de programmes IFEO sans surcoût.</td>
</tr>
</table>

### 🧩 Autres fonctions exclusives et améliorées

<table>
<tr>
<td width="50%" valign="top"><b>Gestionnaire de démarrage en trois sections</b><br>Applications de démarrage, services et tâches planifiées au même endroit, couvrant registre 32/64 bits, dossiers de démarrage, packages d’applications, services auto-démarrés (mémorisation du type de démarrage d’origine entre redémarrages) et tâches planifiées avec colonne de déclencheurs, plus détection de fichiers manquants et réparation en un clic.</td>
<td width="50%" valign="top"><b>Services, connexions et périphériques USB</b><br>Saut par initiale pinyin dans Services ; recherche et déconnexion par port ; vitesse de liaison USB et santé NVMe ponté USB dans Disques.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Remplacer le Gestionnaire des tâches</b><br>Remplace le Gestionnaire des tâches système et répond à Ctrl+Shift+Échap, avec détection de fichier manquant dans les répertoires protégés et réparation en un clic.</td>
<td width="50%" valign="top"><b>Zone de notification native légère et apparence</b><br>Icône native Win32 dans la zone de notification avec utilisation CPU en direct et menu contextuel, icône masquable ; thèmes clair, sombre, OLED noir pur, matériaux Mica et 9 langues d’interface.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Mises à jour configurables et privilèges à la demande</b><br>Configurez votre dépôt et clé publique Minisign dans `resources/app.json` (entièrement hors ligne si vide) ; le service privilégié optionnel permet des actions système sans élever l’interface principale.</td>
<td width="50%" valign="top"><b>Détails soignés</b><br>Règles et priorités via clic droit, sélection multiple et actions par lot, descriptions des sous-processus de navigateur, confirmation avant fin, Échap pour réduire, recherche par initiale pinyin des services, jusqu’à 100 processus suivis, treemap des processus, tri Windows/pinyin, icône de notification masquée, colonne de déclencheurs des tâches planifiées, etc.</td>
</tr>
</table>

### 🪟 Fonctions de base

Processus, Performances, Historique, Verrous de fichiers, Connexions, Services, Démarrage, Paramètres et À propos couvrent l’essentiel, avec recherche, tri, sélection multiple, actions par lot, arrêt des arbres de processus, thèmes clair/sombre/OLED noir pur et 9 langues d’interface.

## 📦 Téléchargement

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases).

| Fichier | Description |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **Installateur, recommandé.** Installe pour tous les utilisateurs dans `Program Files`. L’installation et les mises à jour nécessitent une autorisation d’administrateur. Prend en charge les mises à jour intégrées. |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **Version portable.** Exécutable autonome qui partage les paramètres et l’historique avec la version installée. Les mises à jour automatiques ne sont pas prises en charge. |
| `SHA256SUMS.txt` | Sommes de contrôle SHA-256 des fichiers de la version. |

[Politique de signature du code](#code-signing-policy) · [Politique de confidentialité en anglais](PRIVACY.md#english)

<a id="system-requirements"></a>

## 💻 Configuration requise

- **Système** : Windows 10 22H2, build 19045, ou version ultérieure, y compris Windows 11 ; architectures x64 et ARM64.
- **Graphiques** : périphérique graphique et pilote compatibles avec DirectX 11.

Les versions de Windows vérifiées, les différences fonctionnelles et les autorisations nécessaires sont décrites dans la [documentation de compatibilité](docs/guide/hardware-data.md#系统兼容范围), en chinois.

<a id="build-from-source"></a>

## 🔧 Compilation depuis les sources

Prérequis :

- Chaîne d’outils Rust `stable-x86_64-pc-windows-msvc` ou `stable-aarch64-pc-windows-msvc`, version 1.100.0 ou ultérieure.
- Node.js 26.x à partir de 26.13.1, ou 24.x LTS à partir de 24.22.3, et pnpm 12.18.0.
- Visual Studio Build Tools avec la charge de travail « Développement Desktop en C++ ».

Exécuter dans PowerShell à la racine du dépôt :

```powershell
.\start.bat           # Développement : recompile et redémarre après modification de Rust ou des ressources ; conserve l’instance actuelle en cas d’échec
.\start.bat build     # Compilation de distribution : produit target\release\argusx.exe
```

Le [guide de développement](docs/development/README.md), en chinois, détaille les vérifications du code, la création de l’installateur et le nettoyage des caches.

<a id="keyboard-shortcuts"></a>

## 🔑 Raccourcis clavier

| Action | Touches |
| --- | --- |
| Changer de page | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| Page suivante / précédente | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Rechercher des processus | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Suspendre temporairement l’actualisation | Maintenir <kbd>Ctrl</kbd>, puis relâcher pour reprendre, sur les pages Processus et Performances |
| Ouvrir les détails | <kbd>Enter</kbd> |
| Terminer une tâche | <kbd>Alt</kbd>+<kbd>E</kbd> ou <kbd>Delete</kbd> ; <kbd>Shift</kbd>+<kbd>Delete</kbd> ignore la confirmation |
| Afficher ou masquer la fenêtre, globalement | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

La liste complète se trouve dans **Paramètres → Raccourcis clavier → Voir les raccourcis**. Le [guide d’utilisation](docs/guide/README.md), en chinois, fournit d’autres explications.

<a id="documentation"></a>

## 📚 Documentation

| Document | Contenu |
| --- | --- |
| [Prise en main](docs/start/quick-start.md) | Démarrage rapide, présentation d’ArgusX, installation et mises à jour, comparaison avec le Gestionnaire des tâches Windows |
| [Guide d’utilisation](docs/guide/README.md) | Interface et opérations, zone de notification et raccourcis, paramètres, sources et limites des données matérielles |
| [Guide de développement](docs/development/README.md) | Environnement et commandes, compilation et caches, références et mesures de performances |
| [Architecture](docs/architecture/README.md) | Couches du système, flux de données, technologies et responsabilités des modules |
| [Conception](docs/design/README.md) | Principes de conception, animations des graphiques, apparence et matériaux des fenêtres |
| [Problèmes connus](docs/known-issues.md) | Limites de la version actuelle |
| [Journal des modifications](changelog/fr-FR.md) | Détail des changements de chaque version |

## 🤝 Contribuer

Les signalements de problèmes et les pull requests sont les bienvenus. Consulter d’abord le [guide de contribution](.github/CONTRIBUTING.md), en chinois. Les vulnérabilités doivent être signalées en privé selon la [politique de sécurité](.github/SECURITY.md), également en chinois.

<a id="roadmap"></a>

## 🧭 Feuille de route

La [feuille de route](docs/roadmap.md), en chinois, présente les étapes terminées et le programme complet. Les travaux en cours ou prévus comprennent :

- [ ] **Davantage de capteurs matériels** : élargir la prise en charge du matériel grand public à l’aide du pilote officiel PawnIO ; voir le [matériel pris en charge](docs/guide/hardware-data.md), en chinois.
- [ ] **Raccourcis étendus** : distinguer les modificateurs gauches et droits et accepter les combinaisons composées uniquement de modificateurs ou de deux touches ordinaires.

## 🙏 Remerciements

ArgusX s’appuie sur les projets open source suivants :

| Projet | Utilisation |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | Composants natifs de bureau, fenêtres, tableaux et graphiques |
| [windows-rs](https://github.com/microsoft/windows-rs) | Liaisons Rust vers les API natives de Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Vérifications de développement et création des paquets Windows |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) et d’autres crates Rust | Sérialisation, requêtes réseau et fonctions de base |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Pilote signé et modules de collecte des capteurs facultatifs du noyau |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Références des registres CPU, notamment les tables AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Interfaces de télémétrie GPU |

La liste complète des composants tiers et de leurs licences figure dans [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<a id="license"></a>

## 📄 Licence

ArgusX est un logiciel libre distribué sous la [GNU Affero General Public License](LICENSE), version 3 ou, au choix, toute version ultérieure (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>ArgusX · Gestionnaire de tâches pour Windows · © 2026 Argus contributors</sub>
</div>
