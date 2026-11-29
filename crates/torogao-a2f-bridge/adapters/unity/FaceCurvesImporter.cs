// FaceCurvesImporter.cs — torogao-a2f-bridge Unity adapter.
//
// STATUS: HELD-UNTESTED — see SPEC.md in this directory. Written
// against the documented Unity Editor API; not yet compiled or
// run in an estate project.
//
// Reads a torogao-facecurves/1 document and authors an
// AnimationClip: blendshape channels bind to the target
// SkinnedMeshRenderer as "blendShape.<name>" curves (weights
// scaled 0..1 -> 0..100, Unity's blendshape weight units), bone
// channels bind to Transform curves on same-named bones when
// present. Missing targets are logged by name — never silent.

using System;
using System.Collections.Generic;
using System.IO;
using UnityEditor;
using UnityEngine;

namespace Torogao.A2FBridge
{
    [Serializable]
    internal class FaceCurvesDoc
    {
        public string format;
        public int fps;
        public int frame_count;
        public Channel[] channels;
    }

    [Serializable]
    internal class Channel
    {
        public string name;
        public string kind; // "blendshape" | "bone"
        public float[] values;
    }

    public static class FaceCurvesImporter
    {
        [MenuItem("Torogao/A2F Bridge/Import FaceCurves...")]
        public static void ImportFromMenu()
        {
            string path = EditorUtility.OpenFilePanel(
                "torogao-facecurves/1 document", "", "json");
            if (!string.IsNullOrEmpty(path))
            {
                Import(path, Selection.activeGameObject);
            }
        }

        public static AnimationClip Import(string path, GameObject targetRoot)
        {
            var doc = JsonUtility.FromJson<FaceCurvesDoc>(File.ReadAllText(path));
            if (doc == null || doc.format != "torogao-facecurves/1")
            {
                throw new InvalidDataException(
                    $"not a torogao-facecurves/1 document: {path}");
            }
            if (targetRoot == null)
            {
                throw new ArgumentNullException(nameof(targetRoot),
                    "select the face rig root first");
            }

            var clip = new AnimationClip { frameRate = doc.fps };
            var renderer = targetRoot.GetComponentInChildren<SkinnedMeshRenderer>();
            var missing = new List<string>();

            foreach (var ch in doc.channels)
            {
                var keys = new Keyframe[ch.values.Length];
                if (ch.kind == "blendshape")
                {
                    if (renderer == null ||
                        renderer.sharedMesh.GetBlendShapeIndex(ch.name) < 0)
                    {
                        missing.Add(ch.name);
                        continue;
                    }
                    for (int i = 0; i < keys.Length; i++)
                    {
                        keys[i] = new Keyframe(
                            i / (float)doc.fps, ch.values[i] * 100f);
                    }
                    string relPath = AnimationUtility.CalculateTransformPath(
                        renderer.transform, targetRoot.transform);
                    clip.SetCurve(relPath, typeof(SkinnedMeshRenderer),
                        "blendShape." + ch.name, new AnimationCurve(keys));
                }
                else // bone: "<bone>.<rotation|translation>.<axis>"
                {
                    var parts = ch.name.Split('.');
                    var bone = FindDeepChild(targetRoot.transform, parts[0]);
                    if (bone == null || parts.Length != 3)
                    {
                        missing.Add(ch.name);
                        continue;
                    }
                    string prop =
                        (parts[1] == "rotation" ? "localEulerAnglesRaw." : "localPosition.")
                        + parts[2];
                    for (int i = 0; i < keys.Length; i++)
                    {
                        float v = parts[1] == "rotation"
                            ? ch.values[i] * Mathf.Rad2Deg
                            : ch.values[i];
                        keys[i] = new Keyframe(i / (float)doc.fps, v);
                    }
                    string relPath = AnimationUtility.CalculateTransformPath(
                        bone, targetRoot.transform);
                    clip.SetCurve(relPath, typeof(Transform), prop,
                        new AnimationCurve(keys));
                }
            }

            if (missing.Count > 0)
            {
                Debug.LogWarning(
                    "[a2f-bridge] channels with no target (on record): "
                    + string.Join(", ", missing));
            }
            Debug.Log(
                $"[a2f-bridge] imported {doc.channels.Length - missing.Count}"
                + $"/{doc.channels.Length} channels from {path}");
            return clip;
        }

        private static Transform FindDeepChild(Transform root, string name)
        {
            if (root.name == name) return root;
            foreach (Transform child in root)
            {
                var hit = FindDeepChild(child, name);
                if (hit != null) return hit;
            }
            return null;
        }
    }
}
