export type DevId = { address: number; busNumber: number };

export type Version = { major: number; minor: number; patch: number; build: number };
export type Lcd = { width: number; height: number; bpp: number; sample_mode: number };
export type HardwareType =
    | "Cas"
    | "NonCas"
    | "CasCx"
    | "NonCasCx"
    | { Unknown: number };
// The current state of the calculator.
export type RunLevel =
    | "Recovery"
    | "Os"
    | { Unknown: number };
export type Battery =
    | "Powered"
    | "Low"
    | "Ok"
    | { Unknown: number };
export type Info = { free_storage: number; total_storage: number; free_ram: number; total_ram: number; version: Version; boot1_version: Version; boot2_version: Version; hw_type: HardwareType; clock_speed: number; lcd: Lcd; os_extension: string; file_extension: string; name: string; id: string; run_level: RunLevel; battery: Battery; is_charging: boolean };

export type FileInfo = { path: string; isDir: boolean; date: number; size: number };

export type Progress = { remaining: number; total: number };

export type PartialCmd = { action: 'download'; path: [string, number]; dest?: string }
    | { action: 'upload'; path: string } & ({ src: string } | { file: File })
    | { action: 'uploadOs' } & ({ src: string } | { file: File })
    | { action: 'deleteFile'; path: string }
    | { action: 'deleteDir'; path: string }
    | { action: 'createDir'; path: string }
    | { action: 'move'; src: string; dest: string }
    | { action: 'copy'; src: string; dest: string };

export type Cmd = { id: number } & PartialCmd;

// listVersion: bumped to make the file browser re-list the folder it shows.
// error: shown to the user, e.g. when the calculator stops answering.
// A TI-89 Titanium (src-tauri/src/ti89): what it says about itself, and its folders and
// variables (typ 0x1F is a folder).
export type Ti89Info = { name: string; osVersion: string; bootVersion: string; hwVersion: number; id: string; ramTotal: number; ramFree: number; flashTotal: number; flashFree: number; batteryOk: boolean;
    // On the SilverLink cable (src-tauri/src/ti89/dbus.rs): which model is tried, and whether its OS runs StarPilot-89.
    cable?: boolean; tested?: boolean; amsOk?: boolean; family?: string };
// A TI-89 transfer's progress: what it is, bytes done of total (0 while it isn't known), and what it is doing.
export type Ti89Progress = { title: string; done: number; total: number; name: string };
export type Ti89Entry = { folder: string; name: string; typ: number; size: number; archived: boolean; locked: boolean };

export type Device = { name: string; isCxIi: boolean; isTi89?: boolean; isCable?: boolean; ti89Info?: Ti89Info; ti89Progress?: Ti89Progress; needsDrivers: boolean; info?: Info; progress?: Progress; queue?: Cmd[]; running?: boolean; listVersion?: number; error?: string; restarting?: boolean };

// Files dragged from the computer onto the window (desktop): their paths.
export type FileDropHandlers = { hover(paths: string[]): void; drop(paths: string[]): void; cancel(): void };

export interface GenericDevices {
    devices: Record<string, Device>;
    enumerating: boolean;
    hasEnumerated: boolean;
    errorHandler?: (e: DOMException) => void;

    enumerate(): Promise<void>;
    // Re-scan for calculators without asking the user. Optional: WebUSB cannot
    // scan without a chooser, and reports unplugged devices by itself.
    rescan?(): Promise<void>;
    open(dev: string): Promise<void>;
    close(dev: string): Promise<void>;
    update(dev: string): Promise<void>;
    listDir(dev: DevId | string, path: string): Promise<FileInfo[]>;
    uploadFiles(dev: DevId | string, path: string, files: File[]): Promise<void>;
    // Optional, desktop only: files dropped onto the window from the computer. Resolves to a
    // function that stops listening.
    listenFileDrop?(handlers: FileDropHandlers): Promise<() => void>;
    // Optional, desktop only: send files and folders on the computer, by path, to the folder
    // `path`. Only .tns files are sent; a folder's .tns files go into a folder of the same name.
    // Resolves to what was skipped, for telling the user.
    uploadPaths?(dev: DevId | string, path: string, srcs: string[]): Promise<{ skipped: string[] }>;
    promptUploadFiles(dev: DevId | string, path: string): Promise<void>;
    uploadOs(dev: DevId | string, filter: string): Promise<void>;
    // Optional, desktop only: install the OS file at `src` on the computer.
    uploadOsPath?(dev: DevId | string, src: string): Promise<void>;
    uploadOsFile(dev: DevId | string, file: File): Promise<void>;
    downloadFiles(dev: DevId | string, files: [string, number][]): Promise<void>;
    delete(dev: DevId | string, files: FileInfo[]): Promise<void>;
    createDir(dev: DevId | string, path: string): Promise<void>;
    copy(dev: DevId | string, src: string, dest: string): Promise<void>;
    move(dev: DevId | string, src: string, dest: string): Promise<void>;
    // Optional, desktop on Windows only: install the WinUSB driver an original CX needs, or
    // remove it so that TI's driver is used again. Resolve to whether the calculator came
    // back with the other driver.
    installDriver?(dev: DevId | string): Promise<boolean>;
    restoreTiDriver?(dev: DevId | string): Promise<boolean>;
}

declare module 'vue/types/vue' {
    // 3. Declare augmentation for Vue
    interface Vue {
        $devices: GenericDevices;
    }
}
