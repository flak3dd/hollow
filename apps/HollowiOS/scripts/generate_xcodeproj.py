#!/usr/bin/env python3
"""Generate a clean, deterministic Xcode project for HollowiOS + HollowLiveActivity + HollowiOSTests."""
import hashlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROJ = ROOT / "HollowiOS.xcodeproj"
PROJ.mkdir(parents=True, exist_ok=True)


def oid(seed: str) -> str:
    return hashlib.sha1(seed.encode("utf-8")).hexdigest()[:24].upper()


# File declarations: (logical_key, relative_path_from_ROOT, file_type)
APP_SOURCES = [
    ("HollowAgentActivityAttributes.swift", "Shared/HollowAgentActivityAttributes.swift"),
    ("HollowAppStore.swift", "HollowiOS/App/HollowAppStore.swift"),
    ("HollowiOSApp.swift", "HollowiOS/App/HollowiOSApp.swift"),
    ("RootShellView.swift", "HollowiOS/App/RootShellView.swift"),
    ("FleetView.swift", "HollowiOS/Fleet/FleetView.swift"),
    ("AgentCockpitView.swift", "HollowiOS/Cockpit/AgentCockpitView.swift"),
    ("IsolatedBrowserView.swift", "HollowiOS/Browser/IsolatedBrowserView.swift"),
    ("VaultSettingsView.swift", "HollowiOS/Vault/VaultSettingsView.swift"),
    ("QRScannerView.swift", "HollowiOS/Vault/QRScannerView.swift"),
]

WIDGET_SOURCES = [
    ("HollowAgentActivityAttributes.swift", "Shared/HollowAgentActivityAttributes.swift"),
    ("HollowLiveActivityBundle.swift", "HollowLiveActivity/HollowLiveActivityBundle.swift"),
]

TEST_SOURCES = [
    ("HollowiOSTests.swift", "HollowiOSTests/HollowiOSTests.swift"),
]

RESOURCES = [
    ("Assets.xcassets", "HollowiOS/Assets.xcassets", "folder.assetcatalog"),
    ("PrivacyInfo.xcprivacy", "HollowiOS/PrivacyInfo.xcprivacy", "text.xml"),
]

INFO_PLISTS = [
    ("AppInfo.plist", "HollowiOS/Info.plist", "text.plist.xml"),
    ("WidgetInfo.plist", "HollowLiveActivity/Info.plist", "text.plist.xml"),
]

# Build unique file reference IDs
all_files = {}
for name, path in APP_SOURCES + WIDGET_SOURCES + TEST_SOURCES:
    all_files[path] = (oid(f"fileref:{path}"), name, "sourcecode.swift")
for name, path, ftype in RESOURCES + INFO_PLISTS:
    all_files[path] = (oid(f"fileref:{path}"), name, ftype)

# Product file refs
APP_PRODUCT = oid("product:HollowiOS.app")
WIDGET_PRODUCT = oid("product:HollowLiveActivity.appex")
TEST_PRODUCT = oid("product:HollowiOSTests.xctest")

# Local Swift Package HollowKit
PKG_REF = oid("pkg:HollowKit")
PKG_DEP_APP = oid("pkgdep:app:HollowKit")
PKG_DEP_WIDGET = oid("pkgdep:widget:HollowKit")
PKG_DEP_TEST = oid("pkgdep:test:HollowKit")
PKG_BF_APP = oid("bf:pkg:app:HollowKit")
PKG_BF_WIDGET = oid("bf:pkg:widget:HollowKit")
PKG_BF_TEST = oid("bf:pkg:test:HollowKit")

# Target IDs
APP_TARGET = oid("target:HollowiOS")
WIDGET_TARGET = oid("target:HollowLiveActivity")
TEST_TARGET = oid("target:HollowiOSTests")

# Target dependency / proxy IDs
DEP_WIDGET_IN_APP = oid("dep:widget_in_app")
PROXY_WIDGET = oid("proxy:widget")
DEP_APP_IN_TEST = oid("dep:app_in_test")
PROXY_APP = oid("proxy:app")

# Build phases
APP_SRC_PHASE = oid("phase:app:sources")
APP_FW_PHASE = oid("phase:app:frameworks")
APP_RES_PHASE = oid("phase:app:resources")
APP_EMBED_PHASE = oid("phase:app:embed_appex")

WIDGET_SRC_PHASE = oid("phase:widget:sources")
WIDGET_FW_PHASE = oid("phase:widget:frameworks")
WIDGET_RES_PHASE = oid("phase:widget:resources")

TEST_SRC_PHASE = oid("phase:test:sources")
TEST_FW_PHASE = oid("phase:test:frameworks")
TEST_RES_PHASE = oid("phase:test:resources")

# Embed widget build file
EMBED_WIDGET_BF = oid("bf:embed:HollowLiveActivity.appex")

# Build configurations
PROJ_CFG_LIST = oid("cfglist:project")
PROJ_DBG = oid("cfg:project:Debug")
PROJ_REL = oid("cfg:project:Release")

APP_CFG_LIST = oid("cfglist:app")
APP_DBG = oid("cfg:app:Debug")
APP_REL = oid("cfg:app:Release")

WIDGET_CFG_LIST = oid("cfglist:widget")
WIDGET_DBG = oid("cfg:widget:Debug")
WIDGET_REL = oid("cfg:widget:Release")

TEST_CFG_LIST = oid("cfglist:test")
TEST_DBG = oid("cfg:test:Debug")
TEST_REL = oid("cfg:test:Release")

PROJECT_ID = oid("project:HollowiOS")
MAIN_GROUP = oid("group:main")
PRODUCTS_GROUP = oid("group:products")
SOURCES_GROUP = oid("group:sources")

# BuildFile entries
build_files = []
app_src_bfs = []
for name, path in APP_SOURCES:
    bf = oid(f"bf:app:{path}")
    fr = all_files[path][0]
    build_files.append(f'\t\t{bf} /* {name} in Sources */ = {{isa = PBXBuildFile; fileRef = {fr} /* {name} */; }};')
    app_src_bfs.append((bf, name))

app_res_bfs = []
for name, path, _ in RESOURCES:
    bf = oid(f"bf:appres:{path}")
    fr = all_files[path][0]
    build_files.append(f'\t\t{bf} /* {name} in Resources */ = {{isa = PBXBuildFile; fileRef = {fr} /* {name} */; }};')
    app_res_bfs.append((bf, name))

widget_src_bfs = []
for name, path in WIDGET_SOURCES:
    bf = oid(f"bf:widget:{path}")
    fr = all_files[path][0]
    build_files.append(f'\t\t{bf} /* {name} in Sources */ = {{isa = PBXBuildFile; fileRef = {fr} /* {name} */; }};')
    widget_src_bfs.append((bf, name))

test_src_bfs = []
for name, path in TEST_SOURCES:
    bf = oid(f"bf:test:{path}")
    fr = all_files[path][0]
    build_files.append(f'\t\t{bf} /* {name} in Sources */ = {{isa = PBXBuildFile; fileRef = {fr} /* {name} */; }};')
    test_src_bfs.append((bf, name))

build_files.append(f'\t\t{PKG_BF_APP} /* HollowKit in Frameworks */ = {{isa = PBXBuildFile; productRef = {PKG_DEP_APP} /* HollowKit */; }};')
build_files.append(f'\t\t{PKG_BF_WIDGET} /* HollowKit in Frameworks */ = {{isa = PBXBuildFile; productRef = {PKG_DEP_WIDGET} /* HollowKit */; }};')
build_files.append(f'\t\t{PKG_BF_TEST} /* HollowKit in Frameworks */ = {{isa = PBXBuildFile; productRef = {PKG_DEP_TEST} /* HollowKit */; }};')
build_files.append(f'\t\t{EMBED_WIDGET_BF} /* HollowLiveActivity.appex in Embed Foundation Extensions */ = {{isa = PBXBuildFile; fileRef = {WIDGET_PRODUCT} /* HollowLiveActivity.appex */; settings = {{ATTRIBUTES = (RemoveHeadersOnCopy, ); }}; }};')

file_refs = []
for path, (fr, name, ftype) in sorted(all_files.items()):
    file_refs.append(f'\t\t{fr} /* {name} */ = {{isa = PBXFileReference; lastKnownFileType = {ftype}; name = "{name}"; path = "{path}"; sourceTree = "<group>"; }};')
file_refs.append(f'\t\t{APP_PRODUCT} /* HollowiOS.app */ = {{isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = HollowiOS.app; sourceTree = BUILT_PRODUCTS_DIR; }};')
file_refs.append(f'\t\t{WIDGET_PRODUCT} /* HollowLiveActivity.appex */ = {{isa = PBXFileReference; explicitFileType = "wrapper.app-extension"; includeInIndex = 0; path = HollowLiveActivity.appex; sourceTree = BUILT_PRODUCTS_DIR; }};')
file_refs.append(f'\t\t{TEST_PRODUCT} /* HollowiOSTests.xctest */ = {{isa = PBXFileReference; explicitFileType = wrapper.cfbundle; includeInIndex = 0; path = HollowiOSTests.xctest; sourceTree = BUILT_PRODUCTS_DIR; }};')

pbx = f"""// !$*UTF8*$!
{{
	archiveVersion = 1;
	classes = {{
	}};
	objectVersion = 56;
	objects = {{

/* Begin PBXBuildFile section */
{chr(10).join(build_files)}
/* End PBXBuildFile section */

/* Begin PBXContainerItemProxy section */
		{PROXY_WIDGET} /* PBXContainerItemProxy */ = {{
			isa = PBXContainerItemProxy;
			containerPortal = {PROJECT_ID} /* Project object */;
			proxyType = 1;
			remoteGlobalIDString = {WIDGET_TARGET};
			remoteInfo = HollowLiveActivity;
		}};
		{PROXY_APP} /* PBXContainerItemProxy */ = {{
			isa = PBXContainerItemProxy;
			containerPortal = {PROJECT_ID} /* Project object */;
			proxyType = 1;
			remoteGlobalIDString = {APP_TARGET};
			remoteInfo = HollowiOS;
		}};
/* End PBXContainerItemProxy section */

/* Begin PBXCopyFilesBuildPhase section */
		{APP_EMBED_PHASE} /* Embed Foundation Extensions */ = {{
			isa = PBXCopyFilesBuildPhase;
			buildActionMask = 2147483647;
			dstPath = "";
			dstSubfolderSpec = 13;
			files = (
				{EMBED_WIDGET_BF} /* HollowLiveActivity.appex in Embed Foundation Extensions */,
			);
			name = "Embed Foundation Extensions";
			runOnlyForDeploymentPostprocessing = 0;
		}};
/* End PBXCopyFilesBuildPhase section */

/* Begin PBXFileReference section */
{chr(10).join(file_refs)}
/* End PBXFileReference section */

/* Begin PBXFrameworksBuildPhase section */
		{APP_FW_PHASE} /* Frameworks */ = {{
			isa = PBXFrameworksBuildPhase;
			buildActionMask = 2147483647;
			files = (
				{PKG_BF_APP} /* HollowKit in Frameworks */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{WIDGET_FW_PHASE} /* Frameworks */ = {{
			isa = PBXFrameworksBuildPhase;
			buildActionMask = 2147483647;
			files = (
				{PKG_BF_WIDGET} /* HollowKit in Frameworks */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{TEST_FW_PHASE} /* Frameworks */ = {{
			isa = PBXFrameworksBuildPhase;
			buildActionMask = 2147483647;
			files = (
				{PKG_BF_TEST} /* HollowKit in Frameworks */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
/* End PBXFrameworksBuildPhase section */

/* Begin PBXGroup section */
		{MAIN_GROUP} = {{
			isa = PBXGroup;
			children = (
				{SOURCES_GROUP} /* Sources */,
				{PRODUCTS_GROUP} /* Products */,
			);
			sourceTree = "<group>";
		}};
		{SOURCES_GROUP} /* Sources */ = {{
			isa = PBXGroup;
			children = (
{chr(10).join(f'				{fr} /* {name} */,' for _, (fr, name, _) in sorted(all_files.items()))}
			);
			name = Sources;
			sourceTree = "<group>";
		}};
		{PRODUCTS_GROUP} /* Products */ = {{
			isa = PBXGroup;
			children = (
				{APP_PRODUCT} /* HollowiOS.app */,
				{WIDGET_PRODUCT} /* HollowLiveActivity.appex */,
				{TEST_PRODUCT} /* HollowiOSTests.xctest */,
			);
			name = Products;
			sourceTree = "<group>";
		}};
/* End PBXGroup section */

/* Begin PBXNativeTarget section */
		{APP_TARGET} /* HollowiOS */ = {{
			isa = PBXNativeTarget;
			buildConfigurationList = {APP_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowiOS" */;
			buildPhases = (
				{APP_SRC_PHASE} /* Sources */,
				{APP_FW_PHASE} /* Frameworks */,
				{APP_RES_PHASE} /* Resources */,
				{APP_EMBED_PHASE} /* Embed Foundation Extensions */,
			);
			buildRules = (
			);
			dependencies = (
				{DEP_WIDGET_IN_APP} /* PBXTargetDependency */,
			);
			name = HollowiOS;
			packageProductDependencies = (
				{PKG_DEP_APP} /* HollowKit */,
			);
			productName = HollowiOS;
			productReference = {APP_PRODUCT} /* HollowiOS.app */;
			productType = "com.apple.product-type.application";
		}};
		{WIDGET_TARGET} /* HollowLiveActivity */ = {{
			isa = PBXNativeTarget;
			buildConfigurationList = {WIDGET_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowLiveActivity" */;
			buildPhases = (
				{WIDGET_SRC_PHASE} /* Sources */,
				{WIDGET_FW_PHASE} /* Frameworks */,
				{WIDGET_RES_PHASE} /* Resources */,
			);
			buildRules = (
			);
			dependencies = (
			);
			name = HollowLiveActivity;
			packageProductDependencies = (
				{PKG_DEP_WIDGET} /* HollowKit */,
			);
			productName = HollowLiveActivity;
			productReference = {WIDGET_PRODUCT} /* HollowLiveActivity.appex */;
			productType = "com.apple.product-type.app-extension";
		}};
		{TEST_TARGET} /* HollowiOSTests */ = {{
			isa = PBXNativeTarget;
			buildConfigurationList = {TEST_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowiOSTests" */;
			buildPhases = (
				{TEST_SRC_PHASE} /* Sources */,
				{TEST_FW_PHASE} /* Frameworks */,
				{TEST_RES_PHASE} /* Resources */,
			);
			buildRules = (
			);
			dependencies = (
				{DEP_APP_IN_TEST} /* PBXTargetDependency */,
			);
			name = HollowiOSTests;
			packageProductDependencies = (
				{PKG_DEP_TEST} /* HollowKit */,
			);
			productName = HollowiOSTests;
			productReference = {TEST_PRODUCT} /* HollowiOSTests.xctest */;
			productType = "com.apple.product-type.bundle.unit-test";
		}};
/* End PBXNativeTarget section */

/* Begin PBXProject section */
		{PROJECT_ID} /* Project object */ = {{
			isa = PBXProject;
			attributes = {{
				BuildIndependentTargetsInParallel = 1;
				LastSwiftUpdateCheck = 2630;
				LastUpgradeCheck = 2630;
			}};
			buildConfigurationList = {PROJ_CFG_LIST} /* Build configuration list for PBXProject "HollowiOS" */;
			compatibilityVersion = "Xcode 14.0";
			developmentRegion = en;
			hasScannedForEncodings = 0;
			knownRegions = (
				en,
				Base,
			);
			mainGroup = {MAIN_GROUP};
			packageReferences = (
				{PKG_REF} /* XCLocalSwiftPackageReference "../../packages/HollowKit" */,
			);
			productRefGroup = {PRODUCTS_GROUP} /* Products */;
			projectDirPath = "";
			projectRoot = "";
			targets = (
				{APP_TARGET} /* HollowiOS */,
				{WIDGET_TARGET} /* HollowLiveActivity */,
				{TEST_TARGET} /* HollowiOSTests */,
			);
		}};
/* End PBXProject section */

/* Begin PBXResourcesBuildPhase section */
		{APP_RES_PHASE} /* Resources */ = {{
			isa = PBXResourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
{chr(10).join(f'				{bf} /* {name} in Resources */,' for bf, name in app_res_bfs)}
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{WIDGET_RES_PHASE} /* Resources */ = {{
			isa = PBXResourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{TEST_RES_PHASE} /* Resources */ = {{
			isa = PBXResourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
/* End PBXResourcesBuildPhase section */

/* Begin PBXSourcesBuildPhase section */
		{APP_SRC_PHASE} /* Sources */ = {{
			isa = PBXSourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
{chr(10).join(f'				{bf} /* {name} in Sources */,' for bf, name in app_src_bfs)}
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{WIDGET_SRC_PHASE} /* Sources */ = {{
			isa = PBXSourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
{chr(10).join(f'				{bf} /* {name} in Sources */,' for bf, name in widget_src_bfs)}
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
		{TEST_SRC_PHASE} /* Sources */ = {{
			isa = PBXSourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
{chr(10).join(f'				{bf} /* {name} in Sources */,' for bf, name in test_src_bfs)}
			);
			runOnlyForDeploymentPostprocessing = 0;
		}};
/* End PBXSourcesBuildPhase section */

/* Begin PBXTargetDependency section */
		{DEP_WIDGET_IN_APP} /* PBXTargetDependency */ = {{
			isa = PBXTargetDependency;
			target = {WIDGET_TARGET} /* HollowLiveActivity */;
			targetProxy = {PROXY_WIDGET} /* PBXContainerItemProxy */;
		}};
		{DEP_APP_IN_TEST} /* PBXTargetDependency */ = {{
			isa = PBXTargetDependency;
			target = {APP_TARGET} /* HollowiOS */;
			targetProxy = {PROXY_APP} /* PBXContainerItemProxy */;
		}};
/* End PBXTargetDependency section */

/* Begin XCBuildConfiguration section */
		{PROJ_DBG} /* Debug */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				ALWAYS_SEARCH_USER_PATHS = NO;
				CLANG_ENABLE_MODULES = YES;
				CODE_SIGNING_ALLOWED = NO;
				CODE_SIGN_STYLE = Automatic;
				ENABLE_TESTABILITY = YES;
				IPHONEOS_DEPLOYMENT_TARGET = 17.0;
				ONLY_ACTIVE_ARCH = YES;
				SDKROOT = iphoneos;
				SWIFT_OPTIMIZATION_LEVEL = "-Onone";
				SWIFT_VERSION = 6.0;
				TARGETED_DEVICE_FAMILY = "1,2";
			}};
			name = Debug;
		}};
		{PROJ_REL} /* Release */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				ALWAYS_SEARCH_USER_PATHS = NO;
				CLANG_ENABLE_MODULES = YES;
				CODE_SIGNING_ALLOWED = NO;
				CODE_SIGN_STYLE = Automatic;
				IPHONEOS_DEPLOYMENT_TARGET = 17.0;
				SDKROOT = iphoneos;
				SWIFT_COMPILATION_MODE = wholemodule;
				SWIFT_VERSION = 6.0;
				TARGETED_DEVICE_FAMILY = "1,2";
			}};
			name = Release;
		}};
		{APP_DBG} /* Debug */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = HollowiOS/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios;
				PRODUCT_NAME = "$(TARGET_NAME)";
				SWIFT_EMIT_LOC_STRINGS = YES;
			}};
			name = Debug;
		}};
		{APP_REL} /* Release */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = HollowiOS/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios;
				PRODUCT_NAME = "$(TARGET_NAME)";
				SWIFT_EMIT_LOC_STRINGS = YES;
			}};
			name = Release;
		}};
		{WIDGET_DBG} /* Debug */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = HollowLiveActivity/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
					"@executable_path/../../Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios.liveactivity;
				PRODUCT_NAME = "$(TARGET_NAME)";
				SKIP_INSTALL = YES;
			}};
			name = Debug;
		}};
		{WIDGET_REL} /* Release */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = HollowLiveActivity/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
					"@executable_path/../../Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios.liveactivity;
				PRODUCT_NAME = "$(TARGET_NAME)";
				SKIP_INSTALL = YES;
			}};
			name = Release;
		}};
		{TEST_DBG} /* Debug */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				BUNDLE_LOADER = "$(TEST_HOST)";
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = YES;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
					"@loader_path/Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios.tests;
				PRODUCT_NAME = "$(TARGET_NAME)";
				TEST_HOST = "$(BUILT_PRODUCTS_DIR)/HollowiOS.app/$(BUNDLE_EXECUTABLE_FOLDER_PATH)/HollowiOS";
			}};
			name = Debug;
		}};
		{TEST_REL} /* Release */ = {{
			isa = XCBuildConfiguration;
			buildSettings = {{
				BUNDLE_LOADER = "$(TEST_HOST)";
				CODE_SIGN_IDENTITY = "-";
				CODE_SIGNING_ALLOWED = YES;
				CODE_SIGNING_REQUIRED = NO;
				GENERATE_INFOPLIST_FILE = YES;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
					"@loader_path/Frameworks",
				);
				PRODUCT_BUNDLE_IDENTIFIER = com.hollowbrowser.ios.tests;
				PRODUCT_NAME = "$(TARGET_NAME)";
				TEST_HOST = "$(BUILT_PRODUCTS_DIR)/HollowiOS.app/$(BUNDLE_EXECUTABLE_FOLDER_PATH)/HollowiOS";
			}};
			name = Release;
		}};
/* End XCBuildConfiguration section */

/* Begin XCConfigurationList section */
		{PROJ_CFG_LIST} /* Build configuration list for PBXProject "HollowiOS" */ = {{
			isa = XCConfigurationList;
			buildConfigurations = (
				{PROJ_DBG} /* Debug */,
				{PROJ_REL} /* Release */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Debug;
		}};
		{APP_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowiOS" */ = {{
			isa = XCConfigurationList;
			buildConfigurations = (
				{APP_DBG} /* Debug */,
				{APP_REL} /* Release */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Debug;
		}};
		{WIDGET_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowLiveActivity" */ = {{
			isa = XCConfigurationList;
			buildConfigurations = (
				{WIDGET_DBG} /* Debug */,
				{WIDGET_REL} /* Release */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Debug;
		}};
		{TEST_CFG_LIST} /* Build configuration list for PBXNativeTarget "HollowiOSTests" */ = {{
			isa = XCConfigurationList;
			buildConfigurations = (
				{TEST_DBG} /* Debug */,
				{TEST_REL} /* Release */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Debug;
		}};
/* End XCConfigurationList section */

/* Begin XCLocalSwiftPackageReference section */
		{PKG_REF} /* XCLocalSwiftPackageReference "../../packages/HollowKit" */ = {{
			isa = XCLocalSwiftPackageReference;
			relativePath = "../../packages/HollowKit";
		}};
/* End XCLocalSwiftPackageReference section */

/* Begin XCSwiftPackageProductDependency section */
		{PKG_DEP_APP} /* HollowKit */ = {{
			isa = XCSwiftPackageProductDependency;
			package = {PKG_REF} /* XCLocalSwiftPackageReference "../../packages/HollowKit" */;
			productName = HollowKit;
		}};
		{PKG_DEP_WIDGET} /* HollowKit */ = {{
			isa = XCSwiftPackageProductDependency;
			package = {PKG_REF} /* XCLocalSwiftPackageReference "../../packages/HollowKit" */;
			productName = HollowKit;
		}};
		{PKG_DEP_TEST} /* HollowKit */ = {{
			isa = XCSwiftPackageProductDependency;
			package = {PKG_REF} /* XCLocalSwiftPackageReference "../../packages/HollowKit" */;
			productName = HollowKit;
		}};
/* End XCSwiftPackageProductDependency section */

	}};
	rootObject = {PROJECT_ID} /* Project object */;
}}
"""

(PROJ / "project.pbxproj").write_text(pbx, encoding="utf-8")

# Write shared Xcode scheme so `xcodebuild -scheme HollowiOS test` works cleanly
schemes_dir = PROJ / "xcshareddata" / "xcschemes"
schemes_dir.mkdir(parents=True, exist_ok=True)
scheme_xml = f"""<?xml version="1.0" encoding="UTF-8"?>
<Scheme
   LastUpgradeVersion = "2630"
   version = "1.7">
   <BuildAction
      parallelizeBuildables = "YES"
      buildImplicitDependencies = "YES">
      <BuildActionEntries>
         <BuildActionEntry
            buildForTesting = "YES"
            buildForRunning = "YES"
            buildForProfiling = "YES"
            buildForArchiving = "YES"
            buildForAnalyzing = "YES">
            <BuildableReference
               BuildableIdentifier = "primary"
               BlueprintIdentifier = "{APP_TARGET}"
               BuildableName = "HollowiOS.app"
               BlueprintName = "HollowiOS"
               ReferencedContainer = "container:HollowiOS.xcodeproj">
            </BuildableReference>
         </BuildActionEntry>
      </BuildActionEntries>
   </BuildAction>
   <TestAction
      buildConfiguration = "Debug"
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      shouldUseLaunchSchemeArgsEnv = "YES">
      <Testables>
         <TestableReference
            skipped = "NO">
            <BuildableReference
               BuildableIdentifier = "primary"
               BlueprintIdentifier = "{TEST_TARGET}"
               BuildableName = "HollowiOSTests.xctest"
               BlueprintName = "HollowiOSTests"
               ReferencedContainer = "container:HollowiOS.xcodeproj">
            </BuildableReference>
         </TestableReference>
      </Testables>
   </TestAction>
   <LaunchAction
      buildConfiguration = "Debug"
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      launchStyle = "0"
      useCustomWorkingDirectory = "NO"
      ignoresPersistentStateOnLaunch = "NO"
      debugDocumentVersioning = "YES"
      allowLocationSimulation = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
         <BuildableReference
            BuildableIdentifier = "primary"
            BlueprintIdentifier = "{APP_TARGET}"
            BuildableName = "HollowiOS.app"
            BlueprintName = "HollowiOS"
            ReferencedContainer = "container:HollowiOS.xcodeproj">
         </BuildableReference>
      </BuildableProductRunnable>
   </LaunchAction>
</Scheme>
"""
(schemes_dir / "HollowiOS.xcscheme").write_text(scheme_xml, encoding="utf-8")
print("Generated:", PROJ / "project.pbxproj")
print("Generated:", schemes_dir / "HollowiOS.xcscheme")
